/**
 * PeakBench Verification Ladder (V0 -> V4) State Machine & Anti-Sybil Consensus Engine.
 */

export type VerificationRung = "V0" | "V1" | "V2" | "V3" | "V4";
export type SafetyTier = "baseline" | "safe" | "systems" | "metal";
export type TargetScope = "generic" | "isa_family" | "microarch" | "sku";

export const RUNG_META: Record<
  VerificationRung,
  { label: string; short: string; description: string; rank: number }
> = {
  V0: {
    label: "V0 Correctness Proven",
    short: "V0 CI",
    description: "Static Audit + ASan/UBSan or Rust -F unsafe_code + Guard Page + Blind Seeds",
    rank: 0,
  },
  V1: {
    label: "V1 Model Screened",
    short: "V1 MCA",
    description: "Cross-compiled & static pipeline screened via llvm-mca",
    rank: 1,
  },
  V2: {
    label: "V2 Single-Node A/B",
    short: "V2 Local",
    description: "Single-device interleaved ABABAB race (> 1.015x CI95 lower bound)",
    rank: 2,
  },
  V3: {
    label: "V3 Swarm Consensus",
    short: "V3 Swarm",
    description: "Independent multi-device ABABAB quorum (K >= 5 trusted nodes)",
    rank: 3,
  },
  V4: {
    label: "V4 Lab Attested Gold",
    short: "V4 Gold",
    description: "Official bare-metal runner or hardware-attested execution",
    rank: 4,
  },
};

export const V3_QUORUM_MIN_NODES = 5;
export const PROMOTION_RATIO_THRESHOLD = 1.015;
export const SKU_SPLIT_DIVERGENCE_THRESHOLD = 0.05; // 5% drop vs sibling SKU triggers auto-split

export interface RawPairValidation {
  ok: boolean;
  reason?: string;
  medianRatio: number;
  ci95Low: number;
  ci95High: number;
  cvA: number;
  cvB: number;
}

/** Validate raw ABABAB pairs server-side to reject spoofed/constant synthetic timestamps. */
export function validateRawAbPairs(pairs: [number, number][]): RawPairValidation {
  if (!Array.isArray(pairs) || pairs.length < 12) {
    return { ok: false, reason: "Need at least 12 interleaved ABABAB pairs", medianRatio: 1, ci95Low: 1, ci95High: 1, cvA: 0, cvB: 0 };
  }
  const aVals: number[] = [];
  const bVals: number[] = [];
  const ratios: number[] = [];

  for (const [a, b] of pairs) {
    if (!Number.isFinite(a) || !Number.isFinite(b) || a <= 0 || b <= 0) {
      return { ok: false, reason: "Invalid non-positive timing sample", medianRatio: 1, ci95Low: 1, ci95High: 1, cvA: 0, cvB: 0 };
    }
    aVals.push(a);
    bVals.push(b);
    ratios.push(a / b);
  }

  const calcCv = (arr: number[]) => {
    const mean = arr.reduce((s, x) => s + x, 0) / arr.length;
    const varSum = arr.reduce((s, x) => s + (x - mean) ** 2, 0) / arr.length;
    return mean > 0 ? (Math.sqrt(varSum) / mean) * 100 : 0;
  };
  const cvA = calcCv(aVals);
  const cvB = calcCv(bVals);

  // Real silicon timings never have literally zero jitter across 12+ runs
  if (cvA === 0 && cvB === 0) {
    return { ok: false, reason: "Suspicious zero-jitter synthetic timestamps rejected", medianRatio: 1, ci95Low: 1, ci95High: 1, cvA, cvB };
  }

  const sorted = [...ratios].sort((x, y) => x - y);
  const medianRatio = sorted[Math.floor(sorted.length / 2)];

  // Deterministic bootstrap 95% CI on median ratio
  const B = 400;
  const boot: number[] = [];
  let state = 0x50425f414231n;
  for (let b = 0; b < B; b++) {
    const draw: number[] = [];
    for (let i = 0; i < sorted.length; i++) {
      state = (state * 6364136223846793005n + 1442695040888963407n) & ((1n << 64n) - 1n);
      const idx = Number((state >> 33n) % BigInt(sorted.length));
      draw.push(sorted[idx]);
    }
    draw.sort((x, y) => x - y);
    boot.push(draw[Math.floor(draw.length / 2)]);
  }
  boot.sort((x, y) => x - y);
  const ci95Low = boot[Math.floor(B * 0.025)];
  const ci95High = boot[Math.floor(B * 0.975)];

  return {
    ok: true,
    medianRatio: Number(medianRatio.toFixed(4)),
    ci95Low: Number(ci95Low.toFixed(4)),
    ci95High: Number(ci95High.toFixed(4)),
    cvA: Number(cvA.toFixed(3)),
    cvB: Number(cvB.toFixed(3)),
  };
}

export interface SwarmConsensusEval {
  independentNodes: number;
  quorumTarget: number;
  trimmedMedianRatio: number;
  ci95Low: number;
  promoteToV3: boolean;
  demote: boolean;
}

/** Evaluate V2 -> V3 Swarm Consensus across distinct trusted device/ASN votes. */
export function evaluateSwarmConsensus(
  votes: { deviceHash: string; asnHash: string; voterTrustTier: string; medianRatio: number; accepted: boolean }[]
): SwarmConsensusEval {
  const trusted = votes.filter((v) => v.accepted && v.voterTrustTier !== "anon");
  // Deduplicate by unique deviceHash (1 device = 1 vote) and cap max 2 votes per ASN
  const seenDevices = new Set<string>();
  const asnCount = new Map<string, number>();
  const cleanRatios: number[] = [];

  for (const v of trusted) {
    if (seenDevices.has(v.deviceHash)) continue;
    const ac = asnCount.get(v.asnHash) ?? 0;
    if (ac >= 2) continue;
    seenDevices.add(v.deviceHash);
    asnCount.set(v.asnHash, ac + 1);
    cleanRatios.push(v.medianRatio);
  }

  const k = cleanRatios.length;
  if (k === 0) {
    return {
      independentNodes: 0,
      quorumTarget: V3_QUORUM_MIN_NODES,
      trimmedMedianRatio: 1.0,
      ci95Low: 1.0,
      promoteToV3: false,
      demote: false,
    };
  }

  cleanRatios.sort((a, b) => a - b);
  const trim = k >= 5 ? 1 : 0;
  const trimmed = cleanRatios.slice(trim, k - trim);
  const trimmedMedianRatio = trimmed[Math.floor(trimmed.length / 2)];
  const ci95Low = trimmed[0];

  return {
    independentNodes: k,
    quorumTarget: V3_QUORUM_MIN_NODES,
    trimmedMedianRatio: Number(trimmedMedianRatio.toFixed(4)),
    ci95Low: Number(ci95Low.toFixed(4)),
    promoteToV3: k >= V3_QUORUM_MIN_NODES && ci95Low > PROMOTION_RATIO_THRESHOLD,
    demote: k >= V3_QUORUM_MIN_NODES && trimmedMedianRatio < 0.99,
  };
}
