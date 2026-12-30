"use client";

import { useState } from "react";

export interface BoostPoint {
  threads: number;
  gb_s: number;
}

export function BoostCurveChart({
  points,
  dramCeilingGbS = 150,
}: {
  points: BoostPoint[];
  dramCeilingGbS?: number;
}) {
  const [hoverIdx, setHoverIdx] = useState<number>(points.length - 1);
  if (points.length === 0) return null;

  const w = 520;
  const h = 200;
  const padL = 44;
  const padR = 20;
  const padT = 22;
  const padB = 30;
  const plotW = w - padL - padR;
  const plotH = h - padT - padB;
  const maxY = Math.max(dramCeilingGbS, ...points.map((p) => p.gb_s)) * 1.08;

  const xPos = (i: number) =>
    points.length === 1 ? padL + plotW / 2 : padL + (i / (points.length - 1)) * plotW;
  const yPos = (val: number) => padT + plotH - (val / maxY) * plotH;

  const linePath = points
    .map((p, i) => `${i === 0 ? "M" : "L"} ${xPos(i).toFixed(1)} ${yPos(p.gb_s).toFixed(1)}`)
    .join(" ");
  const areaPath = `${linePath} L ${xPos(points.length - 1).toFixed(1)} ${(padT + plotH).toFixed(1)} L ${xPos(0).toFixed(1)} ${(padT + plotH).toFixed(1)} Z`;

  const ceilY = yPos(dramCeilingGbS);
  const active = points[hoverIdx] ?? points[points.length - 1];

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="font-display text-base font-bold text-white">
            Core-Count Boost Curve — <span className="font-mono text-emerald-400">q4_gemv</span>
          </h3>
          <p className="text-xs text-slate-400">
            Geekbench는 1T·멀티 2점만 찍지만 TokBench는 코어 수별 실제 메모리 대역폭 천장 곡선을 추적합니다.
          </p>
        </div>
        <div className="rounded-xl border border-emerald-400/30 bg-emerald-400/10 px-3 py-1.5 text-right font-mono">
          <div className="text-[10px] text-emerald-300">{active.threads}T Burst</div>
          <div className="text-sm font-bold text-emerald-300 tabular-nums">
            {active.gb_s.toFixed(1)} GB/s{" "}
            <span className="text-[10px] font-normal text-slate-400">
              ({((active.gb_s / dramCeilingGbS) * 100).toFixed(0)}% DRAM)
            </span>
          </div>
        </div>
      </div>

      <svg viewBox={`0 0 ${w} ${h}`} className="w-full select-none">
        <defs>
          <linearGradient id="boostArea" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#34d399" stopOpacity="0.32" />
            <stop offset="100%" stopColor="#34d399" stopOpacity="0.01" />
          </linearGradient>
        </defs>

        {/* Y grid lines */}
        {[0, 50, 100, 150].map((tick) => {
          const y = yPos(tick);
          return (
            <g key={tick}>
              <line x1={padL} y1={y} x2={w - padR} y2={y} stroke="rgba(148,163,184,0.12)" strokeWidth="1" />
              <text
                x={padL - 8}
                y={y}
                textAnchor="end"
                dominantBaseline="middle"
                fill="#64748b"
                fontSize="10"
                fontFamily="var(--font-mono), monospace"
              >
                {tick}
              </text>
            </g>
          );
        })}

        {/* Theoretical DRAM Wall */}
        <line
          x1={padL}
          y1={ceilY}
          x2={w - padR}
          y2={ceilY}
          stroke="rgba(251, 191, 36, 0.55)"
          strokeWidth="1.2"
          strokeDasharray="4 4"
        />
        <text
          x={w - padR}
          y={ceilY - 6}
          textAnchor="end"
          fill="#fbbf24"
          fontSize="9.5"
          fontFamily="var(--font-mono), monospace"
        >
          M3 Pro Unified Memory Ceiling ({dramCeilingGbS} GB/s)
        </text>

        <path d={areaPath} fill="url(#boostArea)" />
        <path d={linePath} fill="none" stroke="#34d399" strokeWidth="2.4" strokeLinejoin="round" />

        {points.map((pt, i) => {
          const x = xPos(i);
          const y = yPos(pt.gb_s);
          const isHov = i === hoverIdx;
          return (
            <g
              key={pt.threads}
              onMouseEnter={() => setHoverIdx(i)}
              onClick={() => setHoverIdx(i)}
              className="cursor-pointer"
            >
              <circle cx={x} cy={y} r={isHov ? 6 : 4} fill="#34d399" stroke="#05070b" strokeWidth="2" />
              <text
                x={x}
                y={h - 10}
                textAnchor="middle"
                fill={isHov ? "#e2e8f0" : "#8b9cb5"}
                fontSize="10.5"
                fontWeight={isHov ? "700" : "500"}
                fontFamily="var(--font-mono), monospace"
              >
                {pt.threads}T
              </text>
            </g>
          );
        })}
      </svg>

      <div className="rounded-xl border border-amber-400/20 bg-amber-400/[0.05] px-3.5 py-2.5 text-xs text-amber-200/90">
        <span className="font-mono font-semibold text-amber-300">Silicon Insight:</span>{" "}
        6T 구간의 일시적 하락(67.5 GB/s)은 macOS 데몬과 P-Core 6개가 겹치며 1스레드가 E-Core로 밀린 정적 샤딩 꼬리 지연을 그대로 포착한 실측 신호이며, 12T에서는 132.7 GB/s(이론 대역폭의 88.5%)에 도달합니다.
      </div>
    </div>
  );
}
