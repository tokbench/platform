import Link from "next/link";
import { notFound } from "next/navigation";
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
  const coreScaling = (q4?.extraMetrics?.core_scaling as { threads: number; gb_s: number }[] | undefined) ?? [];

  return (
    <div className="space-y-6">
      <div className="flex items-center justify-between">
        <div>
          <Link href="/" className="text-xs text-sky-400 hover:underline">
            ← Leaderboard
          </Link>
          <h1 className="mt-1 text-2xl font-bold">{node.displayName}</h1>
          <div className="mt-1 font-mono text-xs text-slate-400">
            Inheritance: {chain.slice().reverse().join(" → ")}
          </div>
        </div>
        <div className="flex gap-3">
          <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/10 px-4 py-2 text-right">
            <div className="text-[11px] text-emerald-300">Systems Index</div>
            <div className="font-mono text-xl font-bold text-emerald-400">{sysIdx}</div>
          </div>
          <div className="rounded-xl border border-sky-500/30 bg-sky-500/10 px-4 py-2 text-right">
            <div className="text-[11px] text-sky-300">Safe Rust Index</div>
            <div className="font-mono text-xl font-bold text-sky-400">{safeIdx}</div>
          </div>
        </div>
      </div>

      {/* Silicon DNA Bar */}
      <div className="grid grid-cols-2 gap-3 rounded-2xl border border-slate-800 bg-[#0f1420] p-5 md:grid-cols-4">
        <div>
          <div className="text-[11px] uppercase text-slate-400">Topology</div>
          <div className="mt-1 font-mono text-base font-semibold">
            {node.pCores}P + {node.eCores}E ({node.pCores + node.eCores}T)
          </div>
        </div>
        <div>
          <div className="text-[11px] uppercase text-slate-400">P-Core L1d / L2</div>
          <div className="mt-1 font-mono text-base font-semibold">
            {node.cachesKb.p_l1d ?? "?"}KB / {node.cachesKb.p_l2 ? `${node.cachesKb.p_l2 / 1024}MB` : "?"}
          </div>
        </div>
        <div>
          <div className="text-[11px] uppercase text-slate-400">Memory</div>
          <div className="mt-1 font-mono text-base font-semibold">{node.ramGb} GB Unified</div>
        </div>
        <div>
          <div className="text-[11px] uppercase text-slate-400">Architecture</div>
          <div className="mt-1 font-mono text-base font-semibold">{node.arch}</div>
        </div>
        <div className="col-span-full flex flex-wrap gap-1.5 pt-2">
          {node.isaFlags.map((f) => (
            <span key={f} className="rounded border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-[11px] text-sky-300">
              {f}
            </span>
          ))}
        </div>
      </div>

      {/* Core-Count Boost Curve */}
      {coreScaling.length > 0 && (
        <div className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5">
          <h2 className="text-base font-bold">Core-Count Boost Curve (`q4_gemv` LLM Decode Bandwidth)</h2>
          <p className="mt-0.5 text-xs text-slate-400">
            1T → All-Core 스레드 확장 시 실제 메모리 대역폭 천장 도달 곡선 (GB/s)
          </p>
          <div className="mt-4 space-y-2.5">
            {coreScaling.map((pt) => {
              const max = Math.max(...coreScaling.map((x) => x.gb_s), 1);
              return (
                <div key={pt.threads} className="grid grid-cols-[72px_1fr_84px] items-center gap-3 text-xs">
                  <span className="font-mono text-slate-300">{pt.threads}T Burst</span>
                  <div className="h-3 overflow-hidden rounded-full bg-slate-800">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-sky-400 to-emerald-400"
                      style={{ width: `${(pt.gb_s / max) * 100}%` }}
                    />
                  </div>
                  <span className="text-right font-mono font-semibold text-emerald-300">{pt.gb_s.toFixed(1)} GB/s</span>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Verification Ladder per Problem */}
      <div className="grid gap-4 md:grid-cols-2">
        {state.problems.map((p) => {
          const sys = resolveChampionKernel(state, p.id, skuId, "systems")?.kernel;
          const safe = resolveChampionKernel(state, p.id, skuId, "safe")?.kernel;
          const votes = sys ? state.abVotes.filter((v) => v.challengerKernelId === sys.id) : [];
          const cons = evaluateSwarmConsensus(votes);
          return (
            <div key={p.id} className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5 space-y-3">
              <div className="flex items-start justify-between">
                <div>
                  <h3 className="font-mono text-base font-bold">{p.id}</h3>
                  <div className="text-xs text-slate-400">{p.bottleneckTarget}</div>
                </div>
                <span className="rounded-md border border-sky-400/40 bg-sky-400/10 px-2 py-0.5 font-mono text-xs text-sky-300">
                  {sys ? RUNG_META[sys.verificationRung].short : "V0"}
                </span>
              </div>
              <div className="grid grid-cols-2 gap-3 rounded-xl bg-[#141b2b] p-3 text-xs">
                <div>
                  <div className="text-slate-400">Systems (C11+SIMD)</div>
                  <div className="mt-0.5 font-mono text-lg font-bold text-emerald-400">
                    {sys?.peakScore.toFixed(2)} <span className="text-xs font-normal text-slate-400">{p.primaryUnit}</span>
                  </div>
                  <div className="font-mono text-[11px] text-slate-400">{sys?.kernelName}</div>
                </div>
                <div>
                  <div className="text-slate-400">Safe (Rust 0-unsafe)</div>
                  <div className="mt-0.5 font-mono text-lg font-bold text-sky-400">
                    {safe?.peakScore.toFixed(2)} <span className="text-xs font-normal text-slate-400">{p.primaryUnit}</span>
                  </div>
                  <div className="font-mono text-[11px] text-slate-400">{safe?.kernelName}</div>
                </div>
              </div>
              <div className="flex items-center justify-between text-xs text-slate-400">
                <span>V3 Swarm Quorum: {cons.independentNodes} / {cons.quorumTarget} independent nodes</span>
                <span>WakeUp: {sys?.coldRampRatio.toFixed(2)}×</span>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
