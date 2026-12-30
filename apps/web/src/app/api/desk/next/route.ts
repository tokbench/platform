import { NextRequest, NextResponse } from "next/server";
import { loadState, resolveChampionKernel, resolveInheritanceChain } from "@/lib/store";
import type { SafetyTier } from "@/lib/ladder";

export const dynamic = "force-dynamic";

export async function GET(req: NextRequest) {
  const state = loadState();
  const skuParam = req.nextUrl.searchParams.get("sku") ?? "sku:apple_m3_pro_6p6e_arm64";
  const skuId = skuParam.startsWith("sku:") ? skuParam : `sku:${skuParam}`;
  const tier = (req.nextUrl.searchParams.get("tier") as SafetyTier) || "systems";

  const chain = resolveInheritanceChain(state, skuId);

  // Rank problems by lowest speedup vs baseline (highest remaining silicon headroom)
  // and prioritize problems still inheriting from a parent instead of SKU-specialized!
  const candidates = state.problems.map((p) => {
    const resolved = resolveChampionKernel(state, p.id, skuId, tier);
    const score = resolved?.kernel.peakScore ?? p.baselineAnchor;
    const speedup = score / p.baselineAnchor;
    const isInherited = resolved ? resolved.inheritedFrom !== skuId : true;
    return {
      problem: p,
      tier,
      targetSku: skuId,
      inheritanceChain: chain,
      currentChampion: resolved?.kernel ?? null,
      inheritedFrom: resolved?.inheritedFrom ?? "generic",
      speedupVsBaseline: Number(speedup.toFixed(3)),
      reason: isInherited ? "sku_specialization_needed" : "high_headroom",
      priorityScore: (isInherited ? 0 : 100) + speedup,
    };
  });

  candidates.sort((a, b) => a.priorityScore - b.priorityScore);
  const next = candidates[0];

  return NextResponse.json({
    mission: next,
    queue: candidates.map((c) => ({
      problem: c.problem.id,
      tier: c.tier,
      speedupVsBaseline: c.speedupVsBaseline,
      reason: c.reason,
      currentRung: c.currentChampion?.verificationRung ?? "V0",
    })),
    agentProtocol: {
      verifyCmd: `tokbench verify problems/${next.problem.id}/kernels/${tier}/<your_kernel>.${tier === "safe" ? "rs" : "c"}`,
      raceCmd: `tokbench race ${next.problem.id} <champion.dylib> <challenger.dylib>`,
      prTargetRepo: process.env.TOKBENCH_KERNELS_REPO ?? "tokbench/kernels",
    },
  });
}
