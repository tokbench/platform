import Link from "next/link";
import { notFound } from "next/navigation";
import { BoostCurveChart, type BoostPoint } from "@/components/BoostCurveChart";
import { evaluateSwarmConsensus, RUNG_META } from "@/lib/ladder";
import { computePeakIndex, loadState, resolveChampionKernel, resolveInheritanceChain } from "@/lib/store";

export const dynamic = "force-dynamic";

export default async function CpuDetailPage({ params }: { params: Promise<{ sku: string }> }) {
  const { sku } = await params;
  const skuId = sku.startsWith("sku:") ? sku : `sku:${sku}`;
  const state = loadState();
  const node = state.targetNodes.find((n) => n.id === skuId);
  if (!node) notFound();

  const chain = resolveInheritanceChain(state, skuId);
  const sysIdx = computePeakIndex(state, skuId, "systems");
  const safeIdx = computePeakIndex(state, skuId, "safe");
  const q4 = resolveChampionKernel(state, "q4_gemv", skuId, "systems")?.kernel;
  const coreScaling = (q4?.extraMetrics?.core_scaling as BoostPoint[] | undefined) ?? [];

  return (
    <div className="space-y-8">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <Link href="/" className="font-mono text-xs text-sky-400 hover:underline">
            ← Overview
          </Link>
          <h1 className="mt-2 font-display text-3xl font-bold text-white">{node.displayName}</h1>
          <div className="mt-2 flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
            {chain
              .slice()
              .reverse()
              .map((c, idx, arr) => (
                <span key={c} className="inline-flex items-center gap-1.5">
                  <span
                    className={`rounded-md border px-2 py-0.5 ${
                      idx === arr.length - 1
                        ? "border-sky-400/50 bg-sky-500/15 text-sky-200"
                        : "border-white/10 bg-white/[0.03] text-slate-400"
                    }`}
                  >
                    {c}
                  </span>
                  {idx < arr.length - 1 && <span className="text-slate-600">→</span>}
                </span>
              ))}
          </div>
        </div>

        <div className="flex gap-3">
          <div className="rounded-2xl border border-emerald-400/30 bg-emerald-500/10 px-4 py-2.5 text-right">
            <div className="font-mono text-[10px] uppercase text-emerald-300">Systems Index</div>
            <div className="font-display text-2xl font-bold text-emerald-300 tabular-nums">
              {sysIdx.toLocaleString()}
            </div>
          </div>
          <div className="rounded-2xl border border-sky-400/30 bg-sky-500/10 px-4 py-2.5 text-right">
            <div className="font-mono text-[10px] uppercase text-sky-300">Safe Rust Index</div>
            <div className="font-display text-2xl font-bold text-sky-300 tabular-nums">
              {safeIdx.toLocaleString()}
            </div>
          </div>
        </div>
      </div>

      {/* Silicon DNA Dossier */}
      <div className="glass-panel grid grid-cols-2 gap-4 rounded-2xl p-6 md:grid-cols-4">
        <div>
          <div className="font-mono text-[10px] uppercase tracking-wider text-slate-500">Core Topology</div>
          <div className="mt-1 font-mono text-lg font-bold text-white">
            {node.pCores}P + {node.eCores}E{" "}
            <span className="text-xs font-normal text-slate-400">({node.pCores + node.eCores}T)</span>
          </div>
        </div>
        <div>
          <div className="font-mono text-[10px] uppercase tracking-wider text-slate-500">P-Core L1d / L2</div>
          <div className="mt-1 font-mono text-lg font-bold text-white">
            {node.cachesKb.p_l1d ?? "?"}KB /{" "}
            {node.cachesKb.p_l2 ? `${node.cachesKb.p_l2 / 1024}MB` : "?"}
          </div>
        </div>
        <div>
          <div className="font-mono text-[10px] uppercase tracking-wider text-slate-500">Unified Memory</div>
          <div className="mt-1 font-mono text-lg font-bold text-white">{node.ramGb} GB</div>
        </div>
        <div>
          <div className="font-mono text-[10px] uppercase tracking-wider text-slate-500">Target ISA</div>
          <div className="mt-1 font-mono text-lg font-bold text-sky-300">{node.arch}</div>
        </div>
        <div className="col-span-full flex flex-wrap gap-1.5 border-t border-white/[0.07] pt-4">
          {node.isaFlags.map((f) => (
            <span
              key={f}
              className="rounded-md border border-white/10 bg-black/40 px-2.5 py-0.5 font-mono text-[11px] text-sky-300"
            >
              {f}
            </span>
          ))}
        </div>
      </div>

      {/* Core-Count Boost Curve */}
      {coreScaling.length > 0 && (
        <div className="glass-panel rounded-2xl p-6">
          <BoostCurveChart points={coreScaling} dramCeilingGbS={150} />
        </div>
      )}

      {/* Per-Problem Cards */}
      <div className="grid gap-4 md:grid-cols-2">
        {state.problems.map((p) => {
          const sys = resolveChampionKernel(state, p.id, skuId, "systems")?.kernel;
          const safe = resolveChampionKernel(state, p.id, skuId, "safe")?.kernel;
          const votes = sys ? state.abVotes.filter((v) => v.challengerKernelId === sys.id) : [];
          const cons = evaluateSwarmConsensus(votes);
          const sp = sys ? sys.peakScore / p.baselineAnchor : 1;
          return (
            <div key={p.id} className="glass-panel glass-panel-hover rounded-2xl p-5 space-y-3.5">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <h3 className="font-mono text-base font-bold text-white">{p.id}</h3>
                  <div className="text-xs text-slate-400">{p.bottleneckTarget}</div>
                </div>
                <div className="flex items-center gap-1.5">
                  <span className="rounded-md bg-amber-400/15 px-2 py-0.5 font-mono text-xs font-bold text-amber-300">
                    {sp.toFixed(2)}×
                  </span>
                  <span className="rounded-md border border-sky-400/30 bg-sky-400/10 px-2 py-0.5 font-mono text-xs text-sky-300">
                    {sys ? RUNG_META[sys.verificationRung].short : "V0"}
                  </span>
                </div>
              </div>
              <div className="grid grid-cols-2 gap-3 rounded-xl border border-white/[0.06] bg-black/40 p-3.5 text-xs">
                <div>
                  <div className="text-slate-400">Systems (C11+SIMD)</div>
                  <div className="mt-1 font-mono text-lg font-bold text-emerald-400 tabular-nums">
                    {sys?.peakScore.toFixed(2)}{" "}
                    <span className="text-[11px] font-normal text-slate-400">{p.primaryUnit}</span>
                  </div>
                  <a
                    href={`https://github.com/tokbench/kernels/blob/main/${sys?.sourcePath ?? ""}`}
                    target="_blank"
                    rel="noreferrer"
                    className="font-mono text-[11px] text-slate-400 hover:text-sky-300"
                  >
                    {sys?.kernelName} ↗
                  </a>
                </div>
                <div>
                  <div className="text-slate-400">Safe (Rust 0-unsafe)</div>
                  <div className="mt-1 font-mono text-lg font-bold text-sky-400 tabular-nums">
                    {safe?.peakScore.toFixed(2)}{" "}
                    <span className="text-[11px] font-normal text-slate-400">{p.primaryUnit}</span>
                  </div>
                  <a
                    href={`https://github.com/tokbench/kernels/blob/main/${safe?.sourcePath ?? ""}`}
                    target="_blank"
                    rel="noreferrer"
                    className="font-mono text-[11px] text-slate-400 hover:text-sky-300"
                  >
                    {safe?.kernelName} ↗
                  </a>
                </div>
              </div>
              <div className="flex items-center justify-between font-mono text-[11px] text-slate-400">
                <span>
                  V3 Quorum: {cons.independentNodes} / {cons.quorumTarget} nodes
                </span>
                <span>WakeUp: {sys?.coldRampRatio.toFixed(2)}×</span>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
