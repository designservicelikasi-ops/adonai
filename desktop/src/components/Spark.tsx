// Tick-level price drawing (several ticks per second, which candle charts cannot show).
import { useMemo } from "react";

export function TickChart({ ticks, height = 220, digits = 5 }: { ticks: [number, number, number][]; height?: number; digits?: number }) {
  const W = 1000;
  const d = useMemo(() => {
    if (ticks.length < 2) return null;
    const t0 = ticks[0][0], t1 = ticks[ticks.length - 1][0];
    const lo = Math.min(...ticks.map((t) => t[1])), hi = Math.max(...ticks.map((t) => t[2]));
    const span = hi - lo || 1e-9;
    const x = (t: number) => ((t - t0) / Math.max(1, t1 - t0)) * W;
    const y = (p: number) => 8 + (1 - (p - lo) / span) * (height - 24);
    const line = (i: 1 | 2) => ticks.map((t, k) => `${k ? "L" : "M"}${x(t[0]).toFixed(1)},${y(t[i]).toFixed(1)}`).join(" ");
    const band = `${line(2)} ${[...ticks].reverse().map((t) => `L${x(t[0]).toFixed(1)},${y(t[1]).toFixed(1)}`).join(" ")} Z`;
    return { bid: line(1), ask: line(2), band, lo, hi, secs: (t1 - t0) / 1000 };
  }, [ticks, height]);
  if (!d) return <div className="flex items-center justify-center text-sm text-fog-500" style={{ height }}>En attente de ticks…</div>;
  return (
    <div className="relative">
      <svg viewBox={`0 0 ${W} ${height}`} preserveAspectRatio="none" className="w-full" style={{ height }} role="img" aria-label="ticks bid et ask">
        <path d={d.band} fill="rgba(198,161,91,.12)" />
        <path d={d.ask} fill="none" stroke="#B43A30" strokeWidth={1.2} vectorEffect="non-scaling-stroke" />
        <path d={d.bid} fill="none" stroke="#1F7A52" strokeWidth={1.2} vectorEffect="non-scaling-stroke" />
      </svg>
      <div className="pointer-events-none absolute right-2 top-1 text-[11px] text-fog-500 num">{d.hi.toFixed(digits)}</div>
      <div className="pointer-events-none absolute bottom-1 right-2 text-[11px] text-fog-500 num">{d.lo.toFixed(digits)}</div>
      <div className="pointer-events-none absolute bottom-1 left-2 text-[11px] text-fog-500">{ticks.length} ticks · {d.secs.toFixed(0)} s · <span className="text-up-400">bid</span> / <span className="text-down-400">ask</span></div>
    </div>
  );
}

/** Horizontal gauge centred on zero, for signed microstructure values. */
export function Signed({ value, max, digits = 1 }: { value: number | null | undefined; max: number; digits?: number }) {
  if (value === null || value === undefined || Number.isNaN(value)) return <span className="text-fog-500">—</span>;
  const pct = Math.max(-1, Math.min(1, value / (max || 1))) * 50;
  return (
    <div className="flex items-center gap-2">
      <div className="relative h-1.5 w-24 rounded bg-ink-750">
        <div className="absolute top-0 h-1.5 w-px bg-fog-500" style={{ left: "50%" }} />
        <div className={pct >= 0 ? "absolute h-1.5 rounded bg-up-500" : "absolute h-1.5 rounded bg-down-500"} style={pct >= 0 ? { left: "50%", width: `${pct}%` } : { right: "50%", width: `${-pct}%` }} />
      </div>
      <span className={value > 0 ? "num text-up-400" : value < 0 ? "num text-down-400" : "num text-fog-400"}>{value > 0 ? "+" : ""}{value.toFixed(digits)}</span>
    </div>
  );
}
