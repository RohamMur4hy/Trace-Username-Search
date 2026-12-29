#[tokio::main]
async fn main() {
    if let Err(error) = trace_app_lib::run().await {
        eprintln!("Trace failed to start: {error}");
        std::process::exit(1);
    }
}
