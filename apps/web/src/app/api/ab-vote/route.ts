import crypto from "crypto";
import { NextRequest, NextResponse } from "next/server";
import { validateRawAbPairs } from "@/lib/ladder";
import { loadState, recordAbVoteAndEvaluate, saveState } from "@/lib/store";

export const dynamic = "force-dynamic";

/** Anti-Sybil ABABAB peer verification vote endpoint (drives V2 -> V3 Swarm Consensus). */
export async function POST(req: NextRequest) {
  try {
    const body = await req.json();
    const nonceStr = String(body.nonce ?? "");
    const rawPairs = body.raw_pairs_ns as [number, number][];
    const problemId = String(body.problem ?? "");
    const skuId = String(body.sku_id ?? "");
    const deviceHash = String(body.device_hash ?? crypto.randomBytes(8).toString("hex"));
    const asnHash = String(body.asn_hash ?? "asn_local");
    const voterTrustTier = (body.voter_trust_tier === "github_verified" || body.voter_trust_tier === "lab")
      ? body.voter_trust_tier
      : "anon";

    const state = loadState();
    const nonceRec = state.nonces.find((n) => n.nonce === nonceStr);
    if (!nonceRec || nonceRec.used || new Date(nonceRec.expiresAt).getTime() < Date.now()) {
      return NextResponse.json({ ok: false, error: "Invalid, expired, or already-used challenge nonce" }, { status: 403 });
    }

    const check = validateRawAbPairs(rawPairs);
    if (!check.ok) {
      return NextResponse.json({ ok: false, error: check.reason }, { status: 400 });
    }

    nonceRec.used = true;
    saveState(state);

    const vote = {
      id: `v_${crypto.randomBytes(5).toString("hex")}`,
      problemId,
      skuId: skuId || nonceRec.skuId,
      championKernelId: nonceRec.championKernelId,
      challengerKernelId: nonceRec.challengerKernelId,
      nonce: nonceStr,
      voterTrustTier,
      deviceHash,
      asnHash,
      medianRatio: check.medianRatio,
      ci95Low: check.ci95Low,
      ci95High: check.ci95High,
      rawPairs,
      accepted: true,
      createdAt: new Date().toISOString(),
    } as const;

    const evaluation = recordAbVoteAndEvaluate(state, vote);
    return NextResponse.json({
      ok: true,
      validation: check,
      voterTrustTier,
      countsTowardV3: voterTrustTier !== "anon",
      ...evaluation,
    });
  } catch (err) {
    return NextResponse.json({ ok: false, error: String(err) }, { status: 400 });
  }
}
