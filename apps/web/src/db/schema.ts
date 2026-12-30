import {
  pgTable,
  text,
  integer,
  doublePrecision,
  boolean,
  timestamp,
  jsonb,
  serial,
} from "drizzle-orm/pg-core";

/** Target inheritance tree: generic -> isa_family -> microarch -> exact sku */
export const targetNodes = pgTable("target_nodes", {
  id: text("id").primaryKey(), // e.g. "sku:apple_m3_pro_6p6e_arm64"
  scope: text("scope").notNull(), // generic | isa_family | microarch | sku
  parentId: text("parent_id"),
  displayName: text("display_name").notNull(),
  arch: text("arch").notNull(),
  topologyJson: jsonb("topology_json").$type<Record<string, unknown>>().default({}).notNull(),
  isaFlagsJson: jsonb("isa_flags_json").$type<string[]>().default([]).notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});

/** Frozen Spec v1.0 Problems */
export const problems = pgTable("problems", {
  id: text("id").primaryKey(),
  specVersion: text("spec_version").notNull(),
  title: text("title").notNull(),
  domain: text("domain").notNull(),
  realWorldUsage: text("real_world_usage").notNull(),
  bottleneckTarget: text("bottleneck_target").notNull(),
  primaryUnit: text("primary_unit").notNull(),
  baselineAnchor: doublePrecision("baseline_anchor").notNull(),
});

/** Kernel compute-path submissions across Safety Tiers (safe | systems | metal) & Verification Ladder (V0..V4) */
export const kernels = pgTable("kernels", {
  id: text("id").primaryKey(),
  problemId: text("problem_id")
    .notNull()
    .references(() => problems.id),
  targetNodeId: text("target_node_id")
    .notNull()
    .references(() => targetNodes.id),
  safetyTier: text("safety_tier").notNull(), // baseline | safe | systems | metal
  kernelName: text("kernel_name").notNull(),
  sourcePath: text("source_path").notNull(),
  sourceSha256: text("source_sha256").notNull(),
  artifactUrl: text("artifact_url"),
  ed25519Sig: text("ed25519_sig"),
  prNumber: integer("pr_number"),
  gitCommitSha: text("git_commit_sha"),
  agentModel: text("agent_model").notNull(),
  authorHandle: text("author_handle").notNull(),
  notes: text("notes").default("").notNull(),
  verificationRung: text("verification_rung").notNull(), // V0 | V1 | V2 | V3 | V4
  isChampion: boolean("is_champion").default(false).notNull(),
  peakScore: doublePrecision("peak_score").notNull(),
  coldRampRatio: doublePrecision("cold_ramp_ratio").default(1.0).notNull(),
  cvPct: doublePrecision("cv_pct").default(0.0).notNull(),
  extraMetricsJson: jsonb("extra_metrics_json").$type<Record<string, unknown>>().default({}).notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});

/** One-time cryptographic nonces issued by /api/manifest for anti-Sybil V3 ABABAB voting */
export const challengeNonces = pgTable("challenge_nonces", {
  nonce: text("nonce").primaryKey(),
  skuId: text("sku_id").notNull(),
  challengerKernelId: text("challenger_kernel_id").notNull(),
  championKernelId: text("champion_kernel_id").notNull(),
  used: boolean("used").default(false).notNull(),
  expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});

/** Interleaved ABABAB peer verification votes for V2 -> V3 Swarm Consensus */
export const abVotes = pgTable("ab_votes", {
  id: serial("id").primaryKey(),
  problemId: text("problem_id").notNull(),
  skuId: text("sku_id").notNull(),
  championKernelId: text("champion_kernel_id").notNull(),
  challengerKernelId: text("challenger_kernel_id").notNull(),
  nonce: text("nonce").notNull(),
  voterTrustTier: text("voter_trust_tier").notNull(), // anon | github_verified | lab
  deviceHash: text("device_hash").notNull(),
  asnHash: text("asn_hash").notNull(),
  medianRatio: doublePrecision("median_ratio").notNull(),
  ci95Low: doublePrecision("ci95_low").notNull(),
  ci95High: doublePrecision("ci95_high").notNull(),
  rawPairsJson: jsonb("raw_pairs_json").$type<[number, number][]>().notNull(),
  accepted: boolean("accepted").default(true).notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});

/** Zero-login end-user benchmark runs (shareable /run/[id]) */
export const benchmarkRuns = pgTable("benchmark_runs", {
  id: text("id").primaryKey(),
  skuId: text("sku_id").notNull(),
  cpuModel: text("cpu_model").notNull(),
  tier: text("tier").notNull(),
  signatureVerified: boolean("signature_verified").default(false).notNull(),
  peakIndex: doublePrecision("peak_index").notNull(),
  hardwareJson: jsonb("hardware_json").$type<Record<string, unknown>>().notNull(),
  resultsJson: jsonb("results_json").$type<Record<string, unknown>[]>().notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});

/** Autonomous AI Agent Desk missions (high headroom or auto-split SKU divergence) */
export const deskLeases = pgTable("desk_leases", {
  id: serial("id").primaryKey(),
  problemId: text("problem_id").notNull(),
  targetNodeId: text("target_node_id").notNull(),
  safetyTier: text("safety_tier").notNull(),
  reason: text("reason").notNull(), // high_headroom | sku_divergence | new_chip
  leasedBy: text("leased_by").notNull(),
  expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
});
