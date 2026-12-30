/**
 * The record board. Add a problem to PROBLEMS or a chip to CHIPS and the board grows.
 * Times are the median p50 of problems/<id>/bench.c in tokbench/kernels.
 */
export const REPO_URL = "https://github.com/tokbench/kernels";

export const PROBLEMS = [
  { id: "utf8_validate", label: "Check UTF-8" },
  { id: "q4_gemv", label: "4-bit matrix" },
  { id: "lz4_block_decode", label: "Unpack LZ4" },
  { id: "varint_decode", label: "Read varints" },
  { id: "u32_intersect", label: "Intersect lists" },
] as const;

export type ProblemId = (typeof PROBLEMS)[number]["id"];

export type BoardRecord = {
  ms: number;
  holder: string;
  /** File name in problems/<id>/kernels/systems/ */
  kernel: string;
};

export type Chip = {
  name: string;
  records: Partial<Record<ProblemId, BoardRecord>>;
};

export const CHIPS: Chip[] = [
  {
    name: "Apple M3 Pro",
    records: {
      utf8_validate: {
        ms: 0.16,
        holder: "TokBench",
        kernel: "apple_m3_pro_6p6e_arm64__neon_unroll64.c",
      },
      q4_gemv: {
        ms: 0.32,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_sdot4.c",
      },
      lz4_block_decode: {
        ms: 0.13,
        holder: "TokBench",
        kernel: "apple_m3_pro_wildcopy.c",
      },
      varint_decode: {
        ms: 0.6,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_dual16.c",
      },
      u32_intersect: {
        ms: 0.52,
        holder: "TokBench",
        kernel: "apple_m3_pro_neon_branchless.c",
      },
    },
  },
  { name: "Apple M4", records: {} },
  { name: "AMD Ryzen 9 9950X", records: {} },
  { name: "Intel Core Ultra 9 285K", records: {} },
  { name: "AWS Graviton4", records: {} },
];

export function kernelUrl(problem: ProblemId, kernel: string) {
  return `${REPO_URL}/blob/main/problems/${problem}/kernels/systems/${kernel}`;
}
