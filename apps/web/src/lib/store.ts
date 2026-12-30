import crypto from "crypto";
import fs from "fs";
import path from "path";
import {
  evaluateSwarmConsensus,
  PROMOTION_RATIO_THRESHOLD,
  type SafetyTier,
  type TargetScope,
  type VerificationRung,
} from "./ladder";

export interface TargetNodeRecord {
  id: string;
  scope: TargetScope;
  parentId: string | null;
  displayName: string;
  arch: string;
  pCores: number;
  eCores: number;
  ramGb: number;
  cachesKb: Record<string, number>;
  isaFlags: string[];
}

export interface ProblemRecord {
  id: string;
  specVersion: string;
  title: string;
  domain: string;
  realWorldUsage: string;
  bottleneckTarget: string;
  primaryUnit: string;
  baselineAnchor: number;
}

export interface KernelRecord {
  id: string;
  problemId: string;
  targetNodeId: string;
  safetyTier: SafetyTier;
  kernelName: string;
  sourcePath: string;
  sourceSha256: string;
  artifactUrl: string | null;
  ed25519Sig: string | null;
  prNumber: number | null;
  agentModel: string;
  authorHandle: string;
  notes: string;
  verificationRung: VerificationRung;
  isChampion: boolean;
  peakScore: number;
  coldRampRatio: number;
  cvPct: number;
  extraMetrics: Record<string, unknown>;
  createdAt: string;
}

export interface AbVoteRecord {
  id: string;
  problemId: string;
  skuId: string;
  championKernelId: string;
  challengerKernelId: string;
  nonce: string;
  voterTrustTier: "anon" | "github_verified" | "lab";
  deviceHash: string;
  asnHash: string;
  medianRatio: number;
  ci95Low: number;
  ci95High: number;
  rawPairs: [number, number][];
  accepted: boolean;
  createdAt: string;
}

export interface BenchmarkRunRecord {
  id: string;
  skuId: string;
  cpuModel: string;
  tier: string;
  signatureVerified: boolean;
  peakIndex: number;
  hardware: Record<string, unknown>;
  results: Record<string, unknown>[];
  createdAt: string;
}

export interface NonceRecord {
  nonce: string;
  skuId: string;
  challengerKernelId: string;
  championKernelId: string;
  used: boolean;
  expiresAt: string;
}

export interface PlatformState {
  targetNodes: TargetNodeRecord[];
  problems: ProblemRecord[];
  kernels: KernelRecord[];
  abVotes: AbVoteRecord[];
  runs: BenchmarkRunRecord[];
  nonces: NonceRecord[];
}

const DATA_FILE = path.join(process.cwd(), "data", "state.json");

function defaultSeedState(): PlatformState {
  const now = new Date().toISOString();
  return {
    targetNodes: [
      {
        id: "generic",
        scope: "generic",
        parentId: null,
        displayName: "Portable C11 / Safe Rust Baseline",
        arch: "any",
        pCores: 1,
        eCores: 0,
        ramGb: 0,
        cachesKb: {},
        isaFlags: [],
      },
      {
        id: "isa:arm64_neon_dotprod_i8mm",
        scope: "isa_family",
        parentId: "generic",
        displayName: "ARMv8.6 NEON + DotProd + I8MM",
        arch: "arm64",
        pCores: 0,
        eCores: 0,
        ramGb: 0,
        cachesKb: {},
        isaFlags: ["AdvSIMD", "FEAT_DotProd", "FEAT_I8MM", "FEAT_FP16"],
      },
      {
        id: "microarch:apple_m3_series",
        scope: "microarch",
        parentId: "isa:arm64_neon_dotprod_i8mm",
        displayName: "Apple M3 Series",
        arch: "arm64",
        pCores: 0,
        eCores: 0,
        ramGb: 0,
        cachesKb: { p_l1i: 192, p_l1d: 128 },
        isaFlags: ["AdvSIMD", "FEAT_DotProd", "FEAT_I8MM", "FEAT_FP16", "FEAT_BF16", "FEAT_AES", "FEAT_SHA3"],
      },
      {
        id: "sku:apple_m3_pro_6p6e_arm64",
        scope: "sku",
        parentId: "microarch:apple_m3_series",
        displayName: "Apple M3 Pro (6P+6E)",
        arch: "arm64",
        pCores: 6,
        eCores: 6,
        ramGb: 36,
        cachesKb: { p_l1i: 192, p_l1d: 128, p_l2: 16384, e_l1d: 64, e_l2: 4096 },
        isaFlags: [
          "AdvSIMD", "FEAT_DotProd", "FEAT_I8MM", "FEAT_FP16", "FEAT_BF16",
          "FEAT_CRC32", "FEAT_AES", "FEAT_SHA256", "FEAT_SHA512", "FEAT_SHA3",
        ],
      },
    ],
    problems: [
      {
        id: "varint_decode",
        specVersion: "1.0",
        title: "Unsigned LEB128 Varint Decode",
        domain: "Serialization / DB / WASM",
        realWorldUsage: "Protobuf, WebAssembly, SQLite, RocksDB, Parquet, Git",
        bottleneckTarget: "Branch predictor, bit manipulation, SIMD shuffle & ILP",
        primaryUnit: "Mvals/s",
        baselineAnchor: 243.3,
      },
      {
        id: "u32_intersect",
        specVersion: "1.0",
        title: "Sorted uint32 Set Intersection",
        domain: "Search Engine / Database",
        realWorldUsage: "Lucene/Elasticsearch posting lists, DuckDB/PostgreSQL joins",
        bottleneckTarget: "csel/cmov, SIMD compare, adaptive galloping",
        primaryUnit: "Melems/s",
        baselineAnchor: 548.9,
      },
      {
        id: "q4_gemv",
        specVersion: "1.0",
        title: "Q4_0 x Q8_0 Quantized GEMV",
        domain: "Local AI / LLM Decode",
        realWorldUsage: "llama.cpp, Ollama, MLX single-token autoregressive decode",
        bottleneckTarget: "4-bit unpack, SDOT/I8MM/VNNI, unified memory bandwidth",
        primaryUnit: "GB/s",
        baselineAnchor: 6.13,
      },
      {
        id: "utf8_validate",
        specVersion: "1.0",
        title: "Strict RFC 3629 UTF-8 Validation",
        domain: "Web / Text / JSON",
        realWorldUsage: "Browsers, JSON parsers, Rust String::from_utf8, HTTP servers",
        bottleneckTarget: "SIMD byte lookup tables (vqtbl1q/pshufb) & vector DFA",
        primaryUnit: "GB/s",
        baselineAnchor: 0.42,
      },
      {
        id: "lz4_block_decode",
        specVersion: "1.0",
        title: "Raw LZ4 Block Decompression",
        domain: "Compression / OS / Storage",
        realWorldUsage: "Linux kernel, ZFS, Chrome, ClickHouse, DuckDB, games",
        bottleneckTarget: "Scalar IPC, unaligned memory, overlapping copy",
        primaryUnit: "GB/s",
        baselineAnchor: 4.32,
      },
    ],
    kernels: [
      /* Real measured Apple M3 Pro baselines, Safe Rust, and Systems C11 NEON kernels */
      {
        id: "k_varint_base",
        problemId: "varint_decode",
        targetNodeId: "generic",
        safetyTier: "baseline",
        kernelName: "baseline",
        sourcePath: "problems/varint_decode/kernels/baseline.c",
        sourceSha256: "35cba378bdfd",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: null,
        agentModel: "reference",
        authorHandle: "peakbench-spec",
        notes: "Frozen portable scalar C11 reference",
        verificationRung: "V4",
        isChampion: true,
        peakScore: 243.3,
        coldRampRatio: 3.01,
        cvPct: 10.78,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_varint_safe_v1",
        problemId: "varint_decode",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "safe",
        kernelName: "rust_safe_fastpath",
        sourcePath: "problems/varint_decode/kernels/safe/rust_safe_fastpath.rs",
        sourceSha256: "298755ae351b",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 1,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Zero-unsafe (#![forbid(unsafe_code)]) unrolled 1..4B fast-path",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 217.62,
        coldRampRatio: 2.68,
        cvPct: 3.12,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_varint_sys_v2",
        problemId: "varint_decode",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "systems",
        kernelName: "apple_m3_pro_neon_dual16",
        sourcePath: "problems/varint_decode/kernels/systems/apple_m3_pro_neon_dual16.c",
        sourceSha256: "53cdb5a54abb",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 2,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "16B dual-issue SWAR movemask + NEON vqtbl1q_u8 LUT breaking pos chain",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 920.25,
        coldRampRatio: 3.29,
        cvPct: 8.4,
        extraMetrics: { peak_gb_s: 9.025 },
        createdAt: now,
      },
      {
        id: "k_u32_base",
        problemId: "u32_intersect",
        targetNodeId: "generic",
        safetyTier: "baseline",
        kernelName: "baseline",
        sourcePath: "problems/u32_intersect/kernels/baseline.c",
        sourceSha256: "2712eb232bdc",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: null,
        agentModel: "reference",
        authorHandle: "peakbench-spec",
        notes: "Frozen two-pointer merge baseline",
        verificationRung: "V4",
        isChampion: true,
        peakScore: 548.85,
        coldRampRatio: 3.3,
        cvPct: 20.57,
        extraMetrics: { dense_melems_s: 476.2, skewed_melems_s: 693.3, sparse_melems_s: 518.6 },
        createdAt: now,
      },
      {
        id: "k_u32_safe_v1",
        problemId: "u32_intersect",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "safe",
        kernelName: "rust_safe_adaptive",
        sourcePath: "problems/u32_intersect/kernels/safe/rust_safe_adaptive.rs",
        sourceSha256: "38ada5c797d3",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 3,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Zero-unsafe adaptive galloping + 4-elem block skip",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 1198.68,
        coldRampRatio: 4.39,
        cvPct: 27.43,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_u32_sys_v2",
        problemId: "u32_intersect",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "systems",
        kernelName: "apple_m3_pro_neon_branchless",
        sourcePath: "problems/u32_intersect/kernels/systems/apple_m3_pro_neon_branchless.c",
        sourceSha256: "ab5ecb57d17a",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 4,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Branchless NEON 4x4 compress-store + broadcast vceqq + galloping",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 1738.86,
        coldRampRatio: 1.52,
        cvPct: 9.8,
        extraMetrics: { dense_melems_s: 1436.1, skewed_melems_s: 3996.1, sparse_melems_s: 1409.1 },
        createdAt: now,
      },
      {
        id: "k_q4_base",
        problemId: "q4_gemv",
        targetNodeId: "generic",
        safetyTier: "baseline",
        kernelName: "baseline",
        sourcePath: "problems/q4_gemv/kernels/baseline.c",
        sourceSha256: "e058ce3f576c",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: null,
        agentModel: "reference",
        authorHandle: "peakbench-spec",
        notes: "Frozen scalar Q4_0 x Q8_0 reference",
        verificationRung: "V4",
        isChampion: true,
        peakScore: 6.13,
        coldRampRatio: 5.16,
        cvPct: 9.57,
        extraMetrics: {
          core_scaling: [
            { threads: 1, gb_s: 6.1 },
            { threads: 2, gb_s: 11.6 },
            { threads: 4, gb_s: 23.2 },
            { threads: 6, gb_s: 20.4 },
            { threads: 12, gb_s: 24.1 },
          ],
        },
        createdAt: now,
      },
      {
        id: "k_q4_safe_v1",
        problemId: "q4_gemv",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "safe",
        kernelName: "rust_safe_blocked4",
        sourcePath: "problems/q4_gemv/kernels/safe/rust_safe_blocked4.rs",
        sourceSha256: "15f15643589f",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 5,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Zero-unsafe 4-row blocked Q4_0 x Q8_0 with cached x_sum8",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 5.31,
        coldRampRatio: 4.89,
        cvPct: 4.52,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_q4_sys_v2",
        problemId: "q4_gemv",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "systems",
        kernelName: "apple_m3_pro_neon_sdot8",
        sourcePath: "problems/q4_gemv/kernels/systems/apple_m3_pro_neon_sdot8.c",
        sourceSha256: "6f8639c95731",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 6,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "8-row NEON SDOT + stack-cached x_sum8 + dual FMA pipes (132.7 GB/s 12T)",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 33.99,
        coldRampRatio: 6.29,
        cvPct: 11.2,
        extraMetrics: {
          peak_gb_s_mt: 132.75,
          core_scaling: [
            { threads: 1, gb_s: 34.0 },
            { threads: 2, gb_s: 64.1 },
            { threads: 4, gb_s: 93.4 },
            { threads: 6, gb_s: 67.5 },
            { threads: 12, gb_s: 132.7 },
          ],
        },
        createdAt: now,
      },
      {
        id: "k_utf8_base",
        problemId: "utf8_validate",
        targetNodeId: "generic",
        safetyTier: "baseline",
        kernelName: "baseline",
        sourcePath: "problems/utf8_validate/kernels/baseline.c",
        sourceSha256: "1bf6bdfb621f",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: null,
        agentModel: "reference",
        authorHandle: "peakbench-spec",
        notes: "Frozen byte-by-byte RFC 3629 validator",
        verificationRung: "V4",
        isChampion: true,
        peakScore: 0.422,
        coldRampRatio: 1.9,
        cvPct: 3.1,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_utf8_safe_v1",
        problemId: "utf8_validate",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "safe",
        kernelName: "rust_safe_std",
        sourcePath: "problems/utf8_validate/kernels/safe/rust_safe_std.rs",
        sourceSha256: "7274fb988cea",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 7,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Zero-unsafe core::str::from_utf8 SWAR validator",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 0.40,
        coldRampRatio: 2.14,
        cvPct: 1.85,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_utf8_sys_v1",
        problemId: "utf8_validate",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "systems",
        kernelName: "apple_m3_pro_neon_lookup",
        sourcePath: "problems/utf8_validate/kernels/systems/apple_m3_pro_neon_lookup.c",
        sourceSha256: "ce4618b99180",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 8,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Keiser-Lemire NEON vqtbl1q_u8 3-table DFA + 64B ASCII fast-path (22.38x ABABAB)",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 9.48,
        coldRampRatio: 1.7,
        cvPct: 4.1,
        extraMetrics: { ab_median_ratio: 22.3839 },
        createdAt: now,
      },
      {
        id: "k_lz4_base",
        problemId: "lz4_block_decode",
        targetNodeId: "generic",
        safetyTier: "baseline",
        kernelName: "baseline",
        sourcePath: "problems/lz4_block_decode/kernels/baseline.c",
        sourceSha256: "fc09c6e2f8b1",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: null,
        agentModel: "reference",
        authorHandle: "peakbench-spec",
        notes: "Frozen scalar raw LZ4 block reference",
        verificationRung: "V4",
        isChampion: true,
        peakScore: 4.32,
        coldRampRatio: 2.1,
        cvPct: 4.4,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_lz4_safe_v1",
        problemId: "lz4_block_decode",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "safe",
        kernelName: "rust_safe_fastcopy",
        sourcePath: "problems/lz4_block_decode/kernels/safe/rust_safe_fastcopy.rs",
        sourceSha256: "486ba8e5f0f2",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 9,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "Zero-unsafe copy_within + exponential doubling overlap decoder",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 7.11,
        coldRampRatio: 4.97,
        cvPct: 49.58,
        extraMetrics: {},
        createdAt: now,
      },
      {
        id: "k_lz4_sys_v1",
        problemId: "lz4_block_decode",
        targetNodeId: "sku:apple_m3_pro_6p6e_arm64",
        safetyTier: "systems",
        kernelName: "apple_m3_pro_wildcopy",
        sourcePath: "problems/lz4_block_decode/kernels/systems/apple_m3_pro_wildcopy.c",
        sourceSha256: "fe961dc669bf",
        artifactUrl: null,
        ed25519Sig: null,
        prNumber: 10,
        agentModel: "Gemini 3 (Antigravity)",
        authorHandle: "antigravity-ai",
        notes: "16B interior wild-copy + memset RLE + guard-page safe tail (2.92x ABABAB)",
        verificationRung: "V2",
        isChampion: true,
        peakScore: 12.85,
        coldRampRatio: 1.8,
        cvPct: 5.3,
        extraMetrics: { ab_median_ratio: 2.9165 },
        createdAt: now,
      },
    ],
    abVotes: [],
    runs: [],
    nonces: [],
  };
}

export function loadState(): PlatformState {
  if (!fs.existsSync(DATA_FILE)) {
    const seed = defaultSeedState();
    saveState(seed);
    return seed;
  }
  return JSON.parse(fs.readFileSync(DATA_FILE, "utf-8")) as PlatformState;
}

export function saveState(state: PlatformState): void {
  fs.mkdirSync(path.dirname(DATA_FILE), { recursive: true });
  fs.writeFileSync(DATA_FILE, JSON.stringify(state, null, 2), "utf-8");
}

/** Resolve inheritance chain [sku, microarch, isa_family, generic] from most-specific to generic. */
export function resolveInheritanceChain(state: PlatformState, targetId: string): string[] {
  const byId = new Map(state.targetNodes.map((n) => [n.id, n]));
  const chain: string[] = [];
  let cur: string | null = targetId;
  while (cur && !chain.includes(cur)) {
    chain.push(cur);
    cur = byId.get(cur)?.parentId ?? null;
  }
  if (!chain.includes("generic")) chain.push("generic");
  return chain;
}

/** Find effective Champion kernel for (problem, sku, safetyTier) walking up inheritance tree. */
export function resolveChampionKernel(
  state: PlatformState,
  problemId: string,
  targetId: string,
  tier: SafetyTier
): { kernel: KernelRecord; inheritedFrom: string } | null {
  const chain = resolveInheritanceChain(state, targetId);
  for (const nodeId of chain) {
    const hit = state.kernels.find(
      (k) => k.problemId === problemId && k.targetNodeId === nodeId && k.safetyTier === tier && k.isChampion
    );
    if (hit) return { kernel: hit, inheritedFrom: nodeId };
  }
  const base = state.kernels.find(
    (k) => k.problemId === problemId && k.safetyTier === "baseline" && k.isChampion
  );
  return base ? { kernel: base, inheritedFrom: base.targetNodeId } : null;
}

export function computePeakIndex(state: PlatformState, skuId: string, tier: SafetyTier): number {
  let logSum = 0;
  let cnt = 0;
  for (const p of state.problems) {
    const resolved = resolveChampionKernel(state, p.id, skuId, tier);
    if (!resolved) continue;
    const ratio = Math.max(resolved.kernel.peakScore / p.baselineAnchor, 0.01);
    logSum += Math.log(ratio);
    cnt += 1;
  }
  if (cnt === 0) return 1000;
  return Number((Math.exp(logSum / cnt) * 1000).toFixed(1));
}

export function issueChallengeNonce(
  state: PlatformState,
  skuId: string,
  championKernelId: string,
  challengerKernelId: string
): NonceRecord {
  const rec: NonceRecord = {
    nonce: crypto.randomBytes(16).toString("hex"),
    skuId,
    championKernelId,
    challengerKernelId,
    used: false,
    expiresAt: new Date(Date.now() + 15 * 60 * 1000).toISOString(),
  };
  state.nonces.push(rec);
  saveState(state);
  return rec;
}

export function recordAbVoteAndEvaluate(state: PlatformState, vote: AbVoteRecord) {
  state.abVotes.push(vote);
  const matching = state.abVotes.filter(
    (v) =>
      v.challengerKernelId === vote.challengerKernelId &&
      v.championKernelId === vote.championKernelId &&
      v.skuId === vote.skuId
  );
  const consensus = evaluateSwarmConsensus(matching);
  const challenger = state.kernels.find((k) => k.id === vote.challengerKernelId);
  let promoted = false;
  if (challenger && consensus.promoteToV3) {
    challenger.verificationRung = "V3";
    for (const k of state.kernels) {
      if (
        k.problemId === challenger.problemId &&
        k.targetNodeId === challenger.targetNodeId &&
        k.safetyTier === challenger.safetyTier
      ) {
        k.isChampion = k.id === challenger.id;
      }
    }
    promoted = true;
  }
  saveState(state);
  return { consensus, promoted, promotionThreshold: PROMOTION_RATIO_THRESHOLD };
}
