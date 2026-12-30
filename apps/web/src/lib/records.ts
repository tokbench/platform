import { cacheLife, cacheTag } from "next/cache";

/**
 * The record board. Live data is fetched from tokbench/kernels/main/records.json
 * via the GitHub Contents API (zero CDN lag on push/revalidate) with raw.githubusercontent.com
 * and a static fallback, cached with 5-minute Next.js Cache Components revalidation.
 */
export const REPO_URL = "https://github.com/tokbench/kernels";
export const RECORDS_API_URL =
  "https://api.github.com/repos/tokbench/kernels/contents/records.json?ref=main";
export const RECORDS_RAW_URL =
  process.env.TOKBENCH_RECORDS_URL ??
  "https://raw.githubusercontent.com/tokbench/kernels/main/records.json";

const GITHUB_LOGIN_RE = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/;
const SAFE_AVATAR_PREFIXES = [
  "https://avatars.githubusercontent.com/",
  "https://github.com/",
] as const;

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

export type GitHubContributor = {
  login: string;
  id?: number;
  name?: string;
  avatar_url: string;
  profile_url: string;
};

export type BoardRecord = {
  ms: number;
  baseline_ms?: number;
  holder: string;
  github?: GitHubContributor;
  pr_number?: number;
  pr_url?: string;
  model?: string;
  /** File name in problems/<id>/kernels/systems/ */
  kernel: string;
  verification?: VerificationStatus;
  updated_at?: string;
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

export type ContributorSummary = {
  login: string;
  name?: string;
  avatar_url: string;
  profile_url: string;
  recordCount: number;
};

export const CHIPS: Chip[] = [
  { name: "Apple M3 Pro", sku_id: null, records: {} },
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

function isSafeAvatarUrl(url: string): boolean {
  return SAFE_AVATAR_PREFIXES.some((prefix) => url.startsWith(prefix));
}

function buildSizedAvatarUrl(id: number | undefined, rawAvatar: string | undefined, login: string): string {
  if (id !== undefined) {
    return `https://avatars.githubusercontent.com/u/${id}?s=64&v=4`;
  }
  if (rawAvatar && isSafeAvatarUrl(rawAvatar)) {
    try {
      const parsed = new URL(rawAvatar);
      if (parsed.hostname === "avatars.githubusercontent.com" && !parsed.searchParams.has("s")) {
        parsed.searchParams.set("s", "64");
      }
      return parsed.toString();
    } catch {
      // fall through to canonical login avatar
    }
  }
  return `https://github.com/${login}.png?size=64`;
}

function parseGitHubContributor(rawGithub: unknown, holderFallback: string): GitHubContributor | undefined {
  if (rawGithub && typeof rawGithub === "object") {
    const g = rawGithub as Record<string, unknown>;
    const login = typeof g.login === "string" ? g.login.trim().replace(/^@/, "") : "";
    if (GITHUB_LOGIN_RE.test(login)) {
      const id =
        typeof g.id === "number" && Number.isInteger(g.id) && g.id > 0 ? g.id : undefined;
      const name = typeof g.name === "string" && g.name.trim() ? g.name.trim() : undefined;
      const rawAvatar = typeof g.avatar_url === "string" ? g.avatar_url.trim() : undefined;
      return {
        login,
        id,
        name,
        avatar_url: buildSizedAvatarUrl(id, rawAvatar, login),
        profile_url: `https://github.com/${login}`,
      };
    }
  }

  // Backward compatibility: derive GitHub profile from `@handle` holder strings
  if (holderFallback.startsWith("@")) {
    const login = holderFallback.slice(1).trim();
    if (GITHUB_LOGIN_RE.test(login)) {
      return {
        login,
        avatar_url: `https://github.com/${login}.png?size=64`,
        profile_url: `https://github.com/${login}`,
      };
    }
  }
  return undefined;
}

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
  const holder = r.holder.trim();
  const github = parseGitHubContributor(r.github, holder);
  const prNumber =
    typeof r.pr_number === "number" && Number.isInteger(r.pr_number) && r.pr_number > 0
      ? r.pr_number
      : undefined;
  const prUrl =
    typeof r.pr_url === "string" && r.pr_url.startsWith("https://github.com/")
      ? r.pr_url
      : undefined;
  const model = typeof r.model === "string" && r.model.trim() ? r.model.trim() : undefined;
  const updatedAt =
    typeof r.updated_at === "string" && r.updated_at.trim() ? r.updated_at.trim() : undefined;

  return {
    ms: r.ms,
    baseline_ms:
      typeof r.baseline_ms === "number" && Number.isFinite(r.baseline_ms) && r.baseline_ms > 0
        ? r.baseline_ms
        : undefined,
    holder,
    github,
    pr_number: prNumber,
    pr_url: prUrl,
    model,
    kernel: r.kernel.trim(),
    verification,
    updated_at: updatedAt,
  };
}

export function parseBoardData(raw: unknown): BoardData | null {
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

async function fetchBoardJson(url: string, headers: Record<string, string>): Promise<BoardData | null> {
  try {
    const res = await fetch(url, {
      headers,
      signal: AbortSignal.timeout(4000),
    });
    if (!res.ok) return null;
    const json: unknown = await res.json();
    return parseBoardData(json);
  } catch {
    return null;
  }
}

export async function loadRecordBoard(): Promise<BoardData> {
  "use cache";
  cacheTag("record-board");
  cacheLife({ stale: 300, revalidate: 300, expire: 86400 });

  // If a custom TOKBENCH_RECORDS_URL override is set, use it first.
  if (process.env.TOKBENCH_RECORDS_URL) {
    const custom = await fetchBoardJson(RECORDS_RAW_URL, { Accept: "application/json" });
    if (custom) return custom;
  } else {
    // Prefer GitHub Contents API for zero CDN staleness after PR merge + webhook revalidation.
    const apiHeaders: Record<string, string> = {
      Accept: "application/vnd.github.raw+json",
      "User-Agent": "tokbench-web",
      "X-GitHub-Api-Version": "2022-11-28",
    };
    const token = process.env.GITHUB_TOKEN?.trim();
    if (token) {
      apiHeaders.Authorization = `Bearer ${token}`;
    }
    const fresh = await fetchBoardJson(RECORDS_API_URL, apiHeaders);
    if (fresh) return fresh;
  }

  // Fallback to raw.githubusercontent.com CDN, then static board.
  const fromRaw = await fetchBoardJson(RECORDS_RAW_URL, { Accept: "application/json" });
  return fromRaw ?? FALLBACK_BOARD;
}

export function formatMs(ms: number): string {
  return ms < 0.1 ? `${ms.toFixed(3)} ms` : `${ms.toFixed(2)} ms`;
}

export function summarizeContributors(chips: Chip[]): ContributorSummary[] {
  const byLogin = new Map<string, ContributorSummary>();
  for (const chip of chips) {
    for (const rec of Object.values(chip.records)) {
      if (!rec?.github) continue;
      const key = rec.github.login.toLowerCase();
      const existing = byLogin.get(key);
      if (existing) {
        existing.recordCount += 1;
        if (!existing.name && rec.github.name) existing.name = rec.github.name;
      } else {
        byLogin.set(key, {
          login: rec.github.login,
          name: rec.github.name,
          avatar_url: rec.github.avatar_url,
          profile_url: rec.github.profile_url,
          recordCount: 1,
        });
      }
    }
  }
  return Array.from(byLogin.values()).sort(
    (a, b) => b.recordCount - a.recordCount || a.login.localeCompare(b.login),
  );
}

export function kernelUrl(problem: string, kernel: string, repoUrl = REPO_URL) {
  const tier = kernel.endsWith(".rs") ? "safe" : "systems";
  return `${repoUrl}/blob/main/problems/${problem}/kernels/${tier}/${kernel}`;
}
