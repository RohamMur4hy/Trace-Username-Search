import type { CSSProperties } from "react";

const DOTS = [
  { x: 24, y: 32, d: 0 },
  { x: 68, y: 22, d: 0.4 },
  { x: 78, y: 58, d: 0.9 },
  { x: 56, y: 74, d: 1.4 },
  { x: 30, y: 68, d: 2.1 },
  { x: 42, y: 20, d: 2.8 },
  { x: 82, y: 40, d: 3.4 },
  { x: 18, y: 52, d: 4.2 },
  { x: 50, y: 42, d: 0.7 },
  { x: 63, y: 46, d: 1.8 },
  { x: 39, y: 52, d: 3.1 },
  { x: 72, y: 68, d: 4.8 },
];

export function Radar({
  active = false,
  compact = false,
}: {
  active?: boolean;
  compact?: boolean;
}) {
  return (
    <div className={`radar ${active ? "is-active" : ""} ${compact ? "is-compact" : ""}`} aria-hidden="true">
      <div className="radar-grid" />
      <div className="radar-sweep" />
      <div className="radar-cross radar-cross-x" />
      <div className="radar-cross radar-cross-y" />
      <div className="radar-rings">
        <span />
        <span />
        <span />
      </div>
      <div className="radar-pulses">
        <span />
        <span />
        <span />
      </div>
      <span className="radar-orbit">
        <span />
      </span>
      {DOTS.map((dot) => (
        <span
          key={`${dot.x}-${dot.y}`}
          className="radar-dot"
          style={
            {
              left: `${dot.x}%`,
              top: `${dot.y}%`,
              animationDelay: `${dot.d}s`,
            } as CSSProperties
          }
        />
      ))}
      <span className="radar-core" />
      <div className="radar-corner radar-corner--tl" />
      <div className="radar-corner radar-corner--tr" />
      <div className="radar-corner radar-corner--bl" />
      <div className="radar-corner radar-corner--br" />
      <span className="radar-tick radar-tick--01" />
      <span className="radar-tick radar-tick--02" />
      <span className="radar-tick radar-tick--03" />
      <span className="radar-tick radar-tick--04" />
    </div>
  );
}
