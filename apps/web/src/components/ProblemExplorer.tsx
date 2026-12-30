"use client";

import { useState } from "react";

export interface ProblemInspectItem {
  id: string;
  title: string;
  domain: string;
  realWorldUsage: string;
  bottleneckTarget: string;
  unit: string;
  baselineScore: number;
  safeScore: number;
  safeKernelName: string;
  safeSourcePath: string;
  safeSnippet: string;
  systemsScore: number;
  systemsKernelName: string;
  systemsSourcePath: string;
  systemsSnippet: string;
  systemsNotes: string;
  systemsRung: string;
  systemsSha: string;
  agentModel: string;
  coldRampRatio: number;
  cvPct: number;
  speedup: number;
  safePctOfSystems: number;
  v3Nodes: number;
  v3Quorum: number;
}

const RUNGS = [
  { id: "V0", name: "Guard-Page CI" },
  { id: "V1", name: "llvm-mca" },
  { id: "V2", name: "ABABAB Local" },
  { id: "V3", name: "Swarm Quorum" },
  { id: "V4", name: "Lab Gold" },
] as const;

const RUNG_RANK: Record<string, number> = { V0: 0, V1: 1, V2: 2, V3: 3, V4: 4 };

export function ProblemExplorer({ items }: { items: ProblemInspectItem[] }) {
  const [selectedId, setSelectedId] = useState<string>(items[3]?.id ?? items[0]?.id ?? "");
  const [codeTab, setCodeTab] = useState<"systems" | "safe">("systems");

  const cur = items.find((x) => x.id === selectedId) ?? items[0];
  if (!cur) return null;

  const curRank = RUNG_RANK[cur.systemsRung] ?? 0;
  const maxVal = Math.max(cur.baselineScore, cur.safeScore, cur.systemsScore, 0.001);
  const safetyTaxPct = Math.max(0, 100 - cur.safePctOfSystems);

  return (
    <div className="grid gap-4 lg:grid-cols-[310px_1fr]">
      {/* Left Selector Rail */}
      <div className="space-y-2">
        {items.map((item) => {
          const active = item.id === cur.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setSelectedId(item.id)}
              className={`w-full rounded-2xl border p-4 text-left transition cursor-pointer ${
                active
                  ? "border-sky-400/50 bg-gradient-to-r from-sky-500/12 via-emerald-500/5 to-transparent shadow-[0_0_28px_-14px_rgba(56,189,248,0.8)]"
                  : "border-white/[0.07] bg-[#0b0e15]/80 hover:border-white/20 hover:bg-[#111622]/90"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-mono text-sm font-bold text-white">{item.id}</span>
                <span className="rounded-md bg-amber-400/15 px-2 py-0.5 font-mono text-[11px] font-bold text-amber-300 tabular-nums">
                  {item.speedup.toFixed(2)}×
                </span>
              </div>
              <div className="mt-1 text-xs text-slate-400">{item.domain}</div>
              <div className="mt-2.5 flex items-center justify-between font-mono text-xs tabular-nums">
                <span className="font-semibold text-emerald-400">
                  {item.systemsScore.toFixed(2)}{" "}
                  <span className="text-[10px] font-normal text-slate-500">{item.unit}</span>
                </span>
                <span className="rounded border border-sky-400/30 bg-sky-400/10 px-1.5 py-0.5 text-[10px] text-sky-300">
                  {item.systemsRung} · V3 {item.v3Nodes}/{item.v3Quorum}
                </span>
              </div>
            </button>
          );
        })}
      </div>

      {/* Right Deep Telemetry Inspector */}
      <div className="glass-panel rounded-2xl p-5 md:p-6 space-y-5">
        {/* Header */}
        <div className="flex flex-wrap items-start justify-between gap-3 border-b border-white/[0.07] pb-4">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="font-display text-xl font-bold text-white">{cur.title}</h3>
              <span className="rounded-full border border-white/10 bg-white/[0.05] px-2.5 py-0.5 font-mono text-[11px] text-slate-300">
                {cur.domain}
              </span>
            </div>
            <p className="mt-1 text-xs text-slate-400">
              <span className="text-slate-300">실사용처:</span> {cur.realWorldUsage}
            </p>
            <p className="mt-0.5 text-xs text-slate-500">
              <span className="text-slate-400">타깃 병목:</span> {cur.bottleneckTarget}
            </p>
          </div>
          <a
            href={`https://github.com/tokbench/kernels/blob/main/${
              codeTab === "systems" ? cur.systemsSourcePath : cur.safeSourcePath
            }`}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/12 bg-white/[0.05] px-3 py-1.5 font-mono text-xs text-slate-200 transition hover:border-sky-400/50 hover:text-sky-200"
          >
            View on GitHub ↗
          </a>
        </div>

        {/* 3-Tier Safety Spectrum Comparison */}
        <div className="space-y-3">
          <div className="flex items-center justify-between text-xs">
            <span className="font-semibold uppercase tracking-wider text-slate-400">
              Safety Spectrum Comparison ({cur.unit})
            </span>
            <span className="font-mono text-sky-300">
              Safe Rust captures {cur.safePctOfSystems.toFixed(1)}% of Systems Ceiling
              {safetyTaxPct > 0 ? ` (Safety Tax ${safetyTaxPct.toFixed(1)}%)` : ""}
            </span>
          </div>

          {[
            {
              label: "Systems (C11+SIMD)",
              kernel: cur.systemsKernelName,
              val: cur.systemsScore,
              barClass: "from-emerald-500 to-teal-300",
              textClass: "text-emerald-300",
            },
            {
              label: "Safe (Rust 0-unsafe)",
              kernel: cur.safeKernelName,
              val: cur.safeScore,
              barClass: "from-sky-500 to-cyan-300",
              textClass: "text-sky-300",
            },
            {
              label: "Baseline (Portable C)",
              kernel: "baseline",
              val: cur.baselineScore,
              barClass: "from-slate-500 to-slate-400",
              textClass: "text-slate-300",
            },
          ].map((row) => (
            <div key={row.label} className="space-y-1">
              <div className="flex items-baseline justify-between text-xs">
                <div className="flex items-center gap-2">
                  <span className="font-medium text-slate-200">{row.label}</span>
                  <span className="font-mono text-[11px] text-slate-500">{row.kernel}</span>
                </div>
                <span className={`font-mono font-bold tabular-nums ${row.textClass}`}>
                  {row.val.toFixed(2)} {cur.unit}
                </span>
              </div>
              <div className="h-2.5 w-full overflow-hidden rounded-full bg-white/[0.06]">
                <div
                  className={`h-full rounded-full bg-gradient-to-r ${row.barClass} transition-all duration-500`}
                  style={{ width: `${Math.max(3, (row.val / maxVal) * 100)}%` }}
                />
              </div>
            </div>
          ))}
        </div>

        {/* Verification Ladder V0 -> V4 Stepper */}
        <div className="rounded-xl border border-white/[0.07] bg-black/35 p-4">
          <div className="mb-3 flex items-center justify-between text-xs">
            <span className="font-semibold text-slate-200">Verification Ladder Status</span>
            <span className="font-mono text-[11px] text-slate-400">
              V3 Quorum: {cur.v3Nodes} / {cur.v3Quorum} independent nodes
            </span>
          </div>
          <div className="grid grid-cols-5 gap-2">
            {RUNGS.map((r, idx) => {
              const reached = idx <= curRank;
              const isCurrent = idx === curRank;
              return (
                <div
                  key={r.id}
                  className={`rounded-lg border px-2 py-2 text-center transition ${
                    isCurrent
                      ? "border-sky-400/60 bg-sky-500/15 text-sky-200 shadow-[0_0_16px_-6px_rgba(56,189,248,0.8)]"
                      : reached
                      ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300"
                      : "border-white/[0.06] bg-white/[0.02] text-slate-500"
                  }`}
                >
                  <div className="font-mono text-xs font-bold">
                    {r.id} {reached ? "✓" : ""}
                  </div>
                  <div className="mt-0.5 truncate text-[10px] opacity-80">{r.name}</div>
                </div>
              );
            })}
          </div>
        </div>

        {/* Telemetry Grid */}
        <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-[10px] uppercase tracking-wider text-slate-500">Cold Wake-Up</div>
            <div className="mt-1 font-mono text-sm font-bold text-white tabular-nums">
              {cur.coldRampRatio.toFixed(2)}×
            </div>
          </div>
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-[10px] uppercase tracking-wider text-slate-500">Burst Stability</div>
            <div className="mt-1 font-mono text-sm font-bold text-white tabular-nums">
              CV {cur.cvPct.toFixed(1)}%
            </div>
          </div>
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-[10px] uppercase tracking-wider text-slate-500">Discovered By</div>
            <div className="mt-1 truncate text-xs font-semibold text-sky-300">{cur.agentModel}</div>
          </div>
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-[10px] uppercase tracking-wider text-slate-500">Artifact SHA</div>
            <div className="mt-1 font-mono text-xs text-slate-300">{cur.systemsSha}</div>
          </div>
        </div>

        {/* Transparent Source Code Peek */}
        <div className="overflow-hidden rounded-xl border border-white/[0.08] bg-[#070a10]">
          <div className="flex items-center justify-between border-b border-white/[0.07] bg-white/[0.02] px-3.5 py-2">
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => setCodeTab("systems")}
                className={`rounded-md px-2.5 py-1 font-mono text-[11px] transition cursor-pointer ${
                  codeTab === "systems"
                    ? "bg-emerald-500/20 text-emerald-300 ring-1 ring-emerald-400/30"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                Systems ({cur.systemsKernelName}.c)
              </button>
              <button
                type="button"
                onClick={() => setCodeTab("safe")}
                className={`rounded-md px-2.5 py-1 font-mono text-[11px] transition cursor-pointer ${
                  codeTab === "safe"
                    ? "bg-sky-500/20 text-sky-300 ring-1 ring-sky-400/30"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                Safe Rust ({cur.safeKernelName}.rs)
              </button>
            </div>
            <span className="hidden font-mono text-[10px] text-slate-500 sm:inline">
              Zero Black-Box · Open MIT/Apache-2.0
            </span>
          </div>
          <pre className="max-h-56 overflow-auto p-4 font-mono text-[11.5px] leading-relaxed text-slate-300">
            <code>{codeTab === "systems" ? cur.systemsSnippet : cur.safeSnippet}</code>
          </pre>
        </div>
      </div>
    </div>
  );
}
