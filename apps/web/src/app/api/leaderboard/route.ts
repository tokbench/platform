import { NextResponse } from "next/server";
import {
  computePeakIndex,
  loadState,
  resolveChampionKernel,
  resolveInheritanceChain,
} from "@/lib/store";
import { evaluateSwarmConsensus, RUNG_META } from "@/lib/ladder";

export const dynamic = "force-dynamic";

export async function GET() {
  const state = loadState();
  const skuNodes = state.targetNodes.filter((n) => n.scope === "sku");

  const skuSummaries = skuNodes.map((sku) => {
    const systemsIndex = computePeakIndex(state, sku.id, "systems");
    const safeIndex = computePeakIndex(state, sku.id, "safe");
    const baselineIndex = computePeakIndex(state, sku.id, "baseline");
    const perProblem = state.problems.map((p) => {
      const base = resolveChampionKernel(state, p.id, sku.id, "baseline");
      const safe = resolveChampionKernel(state, p.id, sku.id, "safe");
      const sys = resolveChampionKernel(state, p.id, sku.id, "systems");
      const votes = sys
        ? state.abVotes.filter((v) => v.challengerKernelId === sys.kernel.id && v.skuId === sku.id)
        : [];
      const consensus = evaluateSwarmConsensus(votes);
      return {
        problem: p,
        baseline: base?.kernel ?? null,
        safe: safe?.kernel ?? null,
        systems: sys?.kernel ?? null,
        inheritedFrom: sys?.inheritedFrom ?? "generic",
        safetyTaxPct:
          safe && sys && sys.kernel.peakScore > 0
            ? Number((((sys.kernel.peakScore - safe.kernel.peakScore) / sys.kernel.peakScore) * 100).toFixed(1))
            : null,
        v3Consensus: consensus,
      };
    });

    return {
      sku,
      inheritanceChain: resolveInheritanceChain(state, sku.id),
      baselineIndex,
      safeIndex,
      systemsIndex,
      perProblem,
    };
  });

  // AI Model Kernel-Engineering Leaderboard
  const byModel = new Map<string, { model: string; champions: number; avgSpeedup: number; sumSpeedup: number; tiers: Set<string> }>();
  for (const k of state.kernels) {
    if (!k.isChampion || k.safetyTier === "baseline") continue;
    const prob = state.problems.find((p) => p.id === k.problemId);
    const speedup = prob ? k.peakScore / prob.baselineAnchor : 1;
    const cur = byModel.get(k.agentModel) ?? { model: k.agentModel, champions: 0, avgSpeedup: 0, sumSpeedup: 0, tiers: new Set() };
    cur.champions += 1;
    cur.sumSpeedup += speedup;
    cur.avgSpeedup = Number((cur.sumSpeedup / cur.champions).toFixed(2));
    cur.tiers.add(k.safetyTier);
    byModel.set(k.agentModel, cur);
  }

  return NextResponse.json({
    specVersion: "1.0",
    rungMeta: RUNG_META,
    problems: state.problems,
    skus: skuSummaries,
    agentModels: [...byModel.values()].map((m) => ({ ...m, tiers: [...m.tiers] })),
    recentRuns: state.runs.slice(-10).reverse(),
  });
}
