import { cacheLife, cacheTag } from "next/cache";

/**
 * The record board. Live data is fetched from tokbench/kernels/main/records.json
 * with 5-minute Next.js Cache Components revalidation and a built-in static fallback.
 */
export const REPO_URL = "https://github.com/tokbench/kernels";
export const RECORDS_RAW_URL =
  process.env.TOKBENCH_RECORDS_URL ??
  "https://raw.githubusercontent.com/tokbench/kernels/main/records.json";

export const PROBLEMS = [
  { id: "utf8_validate", label: "Check UTF-8" },
  { id: "q4_gemv", label: "4-bit matrix" },
  { id: "lz4_block_decode", label: "Unpack LZ4" },
  { id: "varint_decode", label: "Read varints" },
  { id: "u32_intersect", label: "Intersect lists" },
] as const;

export type ProblemEntry = {
  id: string;
  label: string;
};

export type VerificationStatus = "lab_verified" | "self_reported";

export type BoardRecord = {
  ms: number;
  baseline_ms?: number;
  holder: string;
  /** File name in problems/<id>/kernels/systems/ */
  kernel: string;
  verification?: VerificationStatus;
};

export type Chip = {
  name: string;
  sku_id?: string | null;
  records: Record<string, BoardRecord | undefined>;
};

export type BoardData = {
  repoUrl: string;
  problems: ProblemEntry[];
  chips: Chip[];
};

export const CHIPS: Chip[] = [
  {
    name: "Apple M3 Pro",
    sku_id: "apple_m3_pro_6p6e_arm64",
    records: {
      utf8_validate: {
        ms: 0.16,
        baseline_ms: 4.99,
        holder: "TokBench",
        kernel: "apple_m3_pro_6p6e_arm64__neon_unroll64.c",
      },
      q4_gemv: {
        ms: 0.32,
        baseline_ms: 1.63,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_sdot4.c",
      },
      lz4_block_decode: {
        ms: 0.13,
        baseline_ms: 0.5,
        holder: "TokBench",
        kernel: "apple_m3_pro_wildcopy.c",
      },
      varint_decode: {
        ms: 0.6,
        baseline_ms: 2.26,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_dual16.c",
      },
      u32_intersect: {
        ms: 0.52,
        baseline_ms: 1.5,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_branchless.c",
      },
    },
  },
  { name: "Apple M4", sku_id: null, records: {} },
  { name: "AMD Ryzen 9 9950X", sku_id: null, records: {} },
  { name: "Intel Core Ultra 9 285K", sku_id: null, records: {} },
  { name: "AWS Graviton4", sku_id: null, records: {} },
];

const FALLBACK_BOARD: BoardData = {
  repoUrl: REPO_URL,
  problems: PROBLEMS.map((p) => ({ id: p.id, label: p.label })),
  chips: CHIPS,
};

function parseBoardRecord(raw: unknown): BoardRecord | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (
    typeof r.ms !== "number" ||
    !Number.isFinite(r.ms) ||
    r.ms <= 0 ||
    typeof r.holder !== "string" ||
    !r.holder.trim() ||
    typeof r.kernel !== "string" ||
    !r.kernel.trim()
  ) {
    return null;
  }
  const verification: VerificationStatus | undefined =
    r.verification === "lab_verified" || r.verification === "self_reported"
      ? r.verification
      : undefined;
  return {
    ms: r.ms,
    baseline_ms:
      typeof r.baseline_ms === "number" && Number.isFinite(r.baseline_ms) && r.baseline_ms > 0
        ? r.baseline_ms
        : undefined,
    holder: r.holder.trim(),
    kernel: r.kernel.trim(),
    verification,
  };
}

function parseBoardData(raw: unknown): BoardData | null {
  if (!raw || typeof raw !== "object") return null;
  const doc = raw as Record<string, unknown>;
  if (!Array.isArray(doc.problems) || !Array.isArray(doc.chips)) return null;

  const problems: ProblemEntry[] = [];
  for (const item of doc.problems) {
    if (!item || typeof item !== "object") continue;
    const p = item as Record<string, unknown>;
    if (typeof p.id === "string" && p.id.trim() && typeof p.label === "string" && p.label.trim()) {
      problems.push({ id: p.id.trim(), label: p.label.trim() });
    }
  }
  if (problems.length === 0) return null;

  const chips: Chip[] = [];
  for (const item of doc.chips) {
    if (!item || typeof item !== "object") continue;
    const c = item as Record<string, unknown>;
    if (typeof c.name !== "string" || !c.name.trim()) continue;
    const records: Record<string, BoardRecord | undefined> = {};
    if (c.records && typeof c.records === "object") {
      for (const [probId, recVal] of Object.entries(c.records as Record<string, unknown>)) {
        const parsed = parseBoardRecord(recVal);
        if (parsed) records[probId] = parsed;
      }
    }
    chips.push({
      name: c.name.trim(),
      sku_id: typeof c.sku_id === "string" ? c.sku_id : null,
      records,
    });
  }
  if (chips.length === 0) return null;

  const repoUrl =
    typeof doc.repo_url === "string" && doc.repo_url.startsWith("https://")
      ? doc.repo_url
      : REPO_URL;

  return { repoUrl, problems, chips };
}

export async function loadRecordBoard(): Promise<BoardData> {
  "use cache";
  cacheTag("record-board");
  cacheLife({ stale: 300, revalidate: 300, expire: 86400 });

  try {
    const res = await fetch(RECORDS_RAW_URL, {
      headers: { Accept: "application/json" },
      signal: AbortSignal.timeout(4000),
    });
    if (!res.ok) return FALLBACK_BOARD;
    const json: unknown = await res.json();
    return parseBoardData(json) ?? FALLBACK_BOARD;
  } catch {
    return FALLBACK_BOARD;
  }
}

export function kernelUrl(problem: string, kernel: string, repoUrl = REPO_URL) {
  const tier = kernel.endsWith(".rs") ? "safe" : "systems";
  return `${repoUrl}/blob/main/problems/${problem}/kernels/${tier}/${kernel}`;
}
