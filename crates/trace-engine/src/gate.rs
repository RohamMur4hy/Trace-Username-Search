//! Per-host request pacing and cooldown gate.
//!
//! Requests to the same host are serialized with a minimum interval between
//! them. When a host answers with a blocked/rate-limited signal, the gate puts
//! that host in cooldown so subsequent probes are skipped instead of hammering
//! the site. Mirrors the legacy `DomainGate`.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

#[derive(Debug, Default)]
struct HostTiming {
    last: Option<Instant>,
    cooldown_until: Option<Instant>,
}

#[derive(Debug)]
struct HostSlot {
    lock: Arc<AsyncMutex<()>>,
    timing: Mutex<HostTiming>,
}

impl HostSlot {
    fn new() -> Self {
        Self {
            lock: Arc::new(AsyncMutex::new(())),
            timing: Mutex::new(HostTiming::default()),
        }
    }

    fn is_cooling_down(&self) -> bool {
        let timing = self.timing.lock();
        timing
            .cooldown_until
            .map(|until| until > Instant::now())
            .unwrap_or(false)
    }
}

/// Serializes requests per host and pauses hosts that refuse or rate-limit.
#[derive(Debug)]
pub struct DomainGate {
    interval: Duration,
    hosts: Mutex<HashMap<String, Arc<HostSlot>>>,
}

impl DomainGate {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    fn slot(&self, host: &str) -> Arc<HostSlot> {
        let mut hosts = self.hosts.lock();
        hosts
            .entry(host.to_string())
            .or_insert_with(|| Arc::new(HostSlot::new()))
            .clone()
    }

    /// Acquire the per-host lock. Returns `None` when the host is cooling down
    /// (or enters cooldown while this request is waiting for the host lock).
    ///
    /// The returned guard releases the host lock when dropped.
    pub async fn acquire(&self, host: &str) -> Option<OwnedMutexGuard<()>> {
        let slot = self.slot(host);
        if slot.is_cooling_down() {
            return None;
        }
        let guard = slot.lock.clone().lock_owned().await;
        if slot.is_cooling_down() {
            return None;
        }
        let wait = {
            let timing = slot.timing.lock();
            timing
                .last
                .map(|last| (last + self.interval).saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::ZERO)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        if slot.is_cooling_down() {
            return None;
        }
        slot.timing.lock().last = Some(Instant::now());
        Some(guard)
    }

    /// Put a host in cooldown for at least `seconds` (minimum one second).
    /// Existing longer cooldowns are preserved.
    pub fn cool_down(&self, host: &str, seconds: f64) {
        let seconds = if seconds.is_finite() {
            seconds.clamp(1.0, 365.0 * 24.0 * 3600.0)
        } else {
            1.0
        };
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        let slot = self.slot(host);
        let mut timing = slot.timing.lock();
        timing.cooldown_until = Some(match timing.cooldown_until {
            Some(existing) if existing > until => existing,
            _ => until,
        });
    }

    /// Remaining cooldown for a host, if it is currently cooling down.
    pub fn cooldown_remaining(&self, host: &str) -> Option<Duration> {
        let slot = self.hosts.lock().get(host).cloned()?;
        let timing = slot.timing.lock();
        timing
            .cooldown_until
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .filter(|remaining| !remaining.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_blocks_until_expired_and_extends_never_shrinks() {
        let gate = DomainGate::new(Duration::from_millis(10));
        assert!(gate.cooldown_remaining("example.test").is_none());
        gate.cool_down("example.test", 0.2);
        // A shorter cooldown must not shrink the existing one.
        gate.cool_down("example.test", 0.05);
        let remaining = gate.cooldown_remaining("example.test").unwrap();
        assert!(remaining > Duration::from_millis(100));
        assert!(gate.cooldown_remaining("other.test").is_none());
    }

    #[test]
    fn cooldown_minimum_is_one_second() {
        let gate = DomainGate::new(Duration::from_millis(10));
        gate.cool_down("example.test", 0.01);
        assert!(gate.cooldown_remaining("example.test").unwrap() >= Duration::from_millis(900));
        gate.cool_down("neg.test", -5.0);
        assert!(gate.cooldown_remaining("neg.test").unwrap() >= Duration::from_millis(900));
    }

    #[tokio::test]
    async fn same_host_is_paced_but_other_hosts_are_not_blocked() {
        let gate = Arc::new(DomainGate::new(Duration::from_millis(60)));
        let first = gate.acquire("slow.test").await;
        assert!(first.is_some());
        // Release the host lock; the next acquire still waits out the pacing
        // interval measured from the previous request.
        drop(first);
        let started = Instant::now();
        let second = gate.acquire("slow.test").await;
        assert!(second.is_some());
        assert!(started.elapsed() >= Duration::from_millis(45));
        let other_started = Instant::now();
        let other = gate.acquire("fast.test").await;
        assert!(other.is_some());
        assert!(other_started.elapsed() < Duration::from_millis(40));
        drop(second);
        drop(other);
    }

    #[tokio::test]
    async fn cool_down_causes_acquire_to_return_none() {
        let gate = DomainGate::new(Duration::ZERO);
        let guard = gate.acquire("example.test").await.unwrap();
        drop(guard);
        gate.cool_down("example.test", 30.0);
        assert!(gate.acquire("example.test").await.is_none());
        // Other hosts remain unaffected.
        assert!(gate.acquire("other.test").await.is_some());
    }

    #[tokio::test]
    async fn task_waiting_on_host_lock_sees_cooldown() {
        let gate = Arc::new(DomainGate::new(Duration::ZERO));
        let guard = gate.acquire("example.test").await.unwrap();
        let cloned = gate.clone();
        let waiter = tokio::spawn(async move { cloned.acquire("example.test").await.is_some() });
        tokio::time::sleep(Duration::from_millis(20)).await;
        gate.cool_down("example.test", 30.0);
        drop(guard);
        let acquired = waiter.await.unwrap();
        assert!(!acquired);
    }
}
