"use client";

import { useState } from "react";

export interface InteractiveRadarAxis {
  id: string;
  label: string;
  unit: string;
  baselineScore: number;
  safeScore: number;
  systemsScore: number;
  baselineNorm: number;
  safeNorm: number;
  systemsNorm: number;
  speedup: number;
}

export function SiliconRadarInteractive({
  cpuName,
  axes,
}: {
  cpuName: string;
  axes: InteractiveRadarAxis[];
}) {
  const [layer, setLayer] = useState<"overlay" | "systems" | "safe">("overlay");
  const [hoveredIdx, setHoveredIdx] = useState<number>(3); // Default highlight utf8_validate (22x!)

  const cx = 175;
  const cy = 160;
  const radius = 108;
  const n = axes.length;

  const point = (idx: number, val: number) => {
    const angle = (Math.PI * 2 * idx) / n - Math.PI / 2;
    const r = radius * Math.max(0.08, Math.min(1, val));
    return [cx + r * Math.cos(angle), cy + r * Math.sin(angle)] as const;
  };

  const poly = (getter: (a: InteractiveRadarAxis) => number) =>
    axes.map((a, i) => point(i, getter(a)).join(",")).join(" ");

  const activeAxis = axes[hoveredIdx] ?? axes[0];

  return (
    <div className="flex flex-col">
      <div className="mb-2 flex items-center justify-between gap-2">
        <div>
          <div className="font-display text-sm font-semibold text-white">{cpuName}</div>
          <div className="font-mono text-[11px] text-slate-400">5-Axis Silicon X-Ray (Log Scale)</div>
        </div>
        <div className="flex rounded-lg border border-white/10 bg-black/40 p-0.5 text-[11px]">
          {(
            [
              ["overlay", "Overlay"],
              ["systems", "Systems"],
              ["safe", "Safe"],
            ] as const
          ).map(([key, lbl]) => (
            <button
              key={key}
              type="button"
              onClick={() => setLayer(key)}
              className={`rounded-md px-2 py-0.5 font-medium transition cursor-pointer ${
                layer === key
                  ? "bg-white/12 text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {lbl}
            </button>
          ))}
        </div>
      </div>

      <svg viewBox="0 0 350 310" className="mx-auto w-full max-w-[340px] select-none">
        <defs>
          <radialGradient id="sysFill" cx="50%" cy="50%" r="55%">
            <stop offset="0%" stopColor="#34d399" stopOpacity="0.34" />
            <stop offset="100%" stopColor="#10b981" stopOpacity="0.08" />
          </radialGradient>
          <radialGradient id="safeFill" cx="50%" cy="50%" r="55%">
            <stop offset="0%" stopColor="#38bdf8" stopOpacity="0.36" />
            <stop offset="100%" stopColor="#0284c7" stopOpacity="0.08" />
          </radialGradient>
          <filter id="glowEmerald" x="-20%" y="-20%" width="140%" height="140%">
            <feGaussianBlur stdDeviation="3" result="blur" />
            <feMerge>
              <feMergeNode in="blur" />
              <feMergeNode in="SourceGraphic" />
            </feMerge>
          </filter>
        </defs>

        {/* Concentric grid pentagons */}
        {[0.25, 0.5, 0.75, 1].map((ring) => (
          <polygon
            key={ring}
            points={axes.map((_, i) => point(i, ring).join(",")).join(" ")}
            fill="none"
            stroke="rgba(148, 163, 184, 0.14)"
            strokeWidth={ring === 1 ? 1.2 : 0.75}
            strokeDasharray={ring === 1 ? undefined : "2 3"}
          />
        ))}

        {/* Radial spokes & labels */}
        {axes.map((a, i) => {
          const [x, y] = point(i, 1);
          const [lx, ly] = point(i, 1.25);
          const isHov = i === hoveredIdx;
          return (
            <g
              key={a.id}
              onMouseEnter={() => setHoveredIdx(i)}
              onClick={() => setHoveredIdx(i)}
              className="cursor-pointer"
            >
              <line
                x1={cx}
                y1={cy}
                x2={x}
                y2={y}
                stroke={isHov ? "rgba(56,189,248,0.65)" : "rgba(148,163,184,0.16)"}
                strokeWidth={isHov ? 1.4 : 0.9}
              />
              <text
                x={lx}
                y={ly}
                textAnchor="middle"
                dominantBaseline="middle"
                fill={isHov ? "#e2e8f0" : "#8b9cb5"}
                fontSize="10.5"
                fontWeight={isHov ? "700" : "500"}
                fontFamily="var(--font-mono), monospace"
              >
                {a.label}
              </text>
            </g>
          );
        })}

        {/* Baseline reference polygon */}
        <polygon
          points={poly((a) => a.baselineNorm)}
          fill="rgba(100, 116, 139, 0.1)"
          stroke="#64748b"
          strokeWidth="1.2"
          strokeDasharray="3 3"
        />

        {/* Systems C11+SIMD polygon */}
        {(layer === "overlay" || layer === "systems") && (
          <polygon
            points={poly((a) => a.systemsNorm)}
            fill="url(#sysFill)"
            stroke="#34d399"
            strokeWidth="2.2"
            filter="url(#glowEmerald)"
          />
        )}

        {/* Safe Rust polygon */}
        {(layer === "overlay" || layer === "safe") && (
          <polygon
            points={poly((a) => a.safeNorm)}
            fill="url(#safeFill)"
            stroke="#38bdf8"
            strokeWidth="2"
          />
        )}

        {/* Interactive vertices */}
        {axes.map((a, i) => {
          const [sx, sy] = point(i, a.systemsNorm);
          const [rx, ry] = point(i, a.safeNorm);
          const isHov = i === hoveredIdx;
          return (
            <g
              key={`pts-${a.id}`}
              onMouseEnter={() => setHoveredIdx(i)}
              onClick={() => setHoveredIdx(i)}
              className="cursor-pointer"
            >
              {(layer === "overlay" || layer === "systems") && (
                <circle
                  cx={sx}
                  cy={sy}
                  r={isHov ? 5.5 : 3.5}
                  fill="#34d399"
                  stroke="#05070b"
                  strokeWidth="1.5"
                />
              )}
              {(layer === "overlay" || layer === "safe") && (
                <circle
                  cx={rx}
                  cy={ry}
                  r={isHov ? 4.5 : 3}
                  fill="#38bdf8"
                  stroke="#05070b"
                  strokeWidth="1.5"
                />
              )}
            </g>
          );
        })}
      </svg>

      {/* Active Vertex Readout Strip */}
      {activeAxis && (
        <div className="mt-1 rounded-xl border border-white/[0.08] bg-black/45 px-3.5 py-2.5 text-xs">
          <div className="flex items-center justify-between">
            <span className="font-mono font-semibold text-white">{activeAxis.id}</span>
            <span className="rounded-full bg-amber-400/15 px-2 py-0.5 font-mono text-[11px] font-bold text-amber-300">
              {activeAxis.speedup.toFixed(2)}× vs Baseline
            </span>
          </div>
          <div className="mt-2 grid grid-cols-3 gap-2 font-mono text-[11px] tabular-nums">
            <div>
              <span className="text-slate-500">Base</span>
              <div className="text-slate-300">
                {activeAxis.baselineScore.toFixed(2)} <span className="text-[10px] text-slate-500">{activeAxis.unit}</span>
              </div>
            </div>
            <div>
              <span className="text-sky-400">Safe Rust</span>
              <div className="font-semibold text-sky-300">
                {activeAxis.safeScore.toFixed(2)} <span className="text-[10px] text-slate-500">{activeAxis.unit}</span>
              </div>
            </div>
            <div>
              <span className="text-emerald-400">Systems</span>
              <div className="font-bold text-emerald-300">
                {activeAxis.systemsScore.toFixed(2)} <span className="text-[10px] text-slate-500">{activeAxis.unit}</span>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
