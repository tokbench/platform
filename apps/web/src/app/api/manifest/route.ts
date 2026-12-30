import { NextRequest, NextResponse } from "next/server";
import {
  issueChallengeNonce,
  loadState,
  resolveChampionKernel,
  resolveInheritanceChain,
} from "@/lib/store";
import type { SafetyTier } from "@/lib/ladder";

export const dynamic = "force-dynamic";

/** End-user CLI manifest endpoint: resolves SKU inheritance + pairs V2 challengers + issues one-time Nonce. */
export async function GET(req: NextRequest) {
  const state = loadState();
  const rawSku = req.nextUrl.searchParams.get("sku") ?? "sku:apple_m3_pro_6p6e_arm64";
  const skuId = rawSku.startsWith("sku:") ? rawSku : `sku:${rawSku}`;
  const tier = (req.nextUrl.searchParams.get("tier") as SafetyTier) || "systems";

  const chain = resolveInheritanceChain(state, skuId);
  const resolvedProblems = state.problems.map((p) => {
    const champ = resolveChampionKernel(state, p.id, skuId, tier);
    // Find any V2 challenger awaiting V3 Swarm Consensus for this problem & tier
    const challenger = state.kernels.find(
      (k) =>
        k.problemId === p.id &&
        k.safetyTier === tier &&
        k.verificationRung === "V2" &&
        k.id !== champ?.kernel.id
    );
    const nonceRec =
      champ && challenger
        ? issueChallengeNonce(state, skuId, champ.kernel.id, challenger.id)
        : null;

    return {
      problemId: p.id,
      specVersion: p.specVersion,
      champion: champ?.kernel ?? null,
      inheritedFrom: champ?.inheritedFrom ?? "generic",
      abChallenge: challenger && nonceRec
        ? {
            challenger,
            nonce: nonceRec.nonce,
            expiresAt: nonceRec.expiresAt,
          }
        : null,
    };
  });

  return NextResponse.json({
    skuId,
    tier,
    inheritanceChain: chain,
    problems: resolvedProblems,
  });
}
