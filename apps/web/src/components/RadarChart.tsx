import React from "react";

export interface RadarAxis {
  label: string;
  baselineNorm: number; // log-normalized [0..1]
  safeNorm: number;
  systemsNorm: number;
  rawSystemsLabel: string;
}

export function SiliconRadarChart({ axes }: { axes: RadarAxis[] }) {
  const cx = 160;
  const cy = 150;
  const radius = 104;
  const n = axes.length;

  const point = (idx: number, val: number) => {
    const angle = (Math.PI * 2 * idx) / n - Math.PI / 2;
    const r = radius * Math.max(0.08, Math.min(1, val));
    return [cx + r * Math.cos(angle), cy + r * Math.sin(angle)] as const;
  };

  const poly = (getter: (a: RadarAxis) => number) =>
    axes.map((a, i) => point(i, getter(a)).join(",")).join(" ");

  return (
    <div className="flex flex-col items-center">
      <svg viewBox="0 0 320 300" className="w-full max-w-[320px]">
        {[0.25, 0.5, 0.75, 1].map((ring) => (
          <polygon
            key={ring}
            points={axes.map((_, i) => point(i, ring).join(",")).join(" ")}
            fill="none"
            stroke="#1e293b"
            strokeWidth={ring === 1 ? 1.2 : 0.8}
          />
        ))}
        {axes.map((a, i) => {
          const [x, y] = point(i, 1);
          const [lx, ly] = point(i, 1.24);
          return (
            <g key={a.label}>
              <line x1={cx} y1={cy} x2={x} y2={y} stroke="#1e293b" strokeWidth="1" />
              <text
                x={lx}
                y={ly}
                textAnchor="middle"
                dominantBaseline="middle"
                fill="#94a3b8"
                fontSize="10"
                fontFamily="ui-monospace, SFMono-Regular, monospace"
              >
                {a.label}
              </text>
            </g>
          );
        })}

        {/* Systems C11 Ceiling */}
        <polygon
          points={poly((a) => a.systemsNorm)}
          fill="rgba(52, 211, 153, 0.16)"
          stroke="#34d399"
          strokeWidth="2"
        />
        {/* Safe Rust Ceiling */}
        <polygon
          points={poly((a) => a.safeNorm)}
          fill="rgba(56, 189, 248, 0.18)"
          stroke="#38bdf8"
          strokeWidth="2"
        />
        {/* Portable Baseline */}
        <polygon
          points={poly((a) => a.baselineNorm)}
          fill="rgba(148, 163, 184, 0.12)"
          stroke="#64748b"
          strokeWidth="1.5"
          strokeDasharray="3 3"
        />
      </svg>
      <div className="mt-1 flex flex-wrap justify-center gap-4 text-xs text-slate-400">
        <span className="flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm bg-emerald-400" /> Systems (C11+SIMD)
        </span>
        <span className="flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm bg-sky-400" /> Safe (Rust 0-unsafe)
        </span>
        <span className="flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm bg-slate-500" /> Baseline
        </span>
      </div>
    </div>
  );
}
