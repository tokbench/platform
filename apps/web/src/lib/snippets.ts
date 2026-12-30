import fs from "fs";
import path from "path";

const FALLBACK_SNIPPETS: Record<string, string> = {
  "problems/utf8_validate/kernels/systems/apple_m3_pro_neon_lookup.c": `// Keiser-Lemire NEON vqtbl1q_u8 3-table UTF-8 DFA (9.48 GB/s, 22.38x ABABAB)
uint8x16_t prev1 = vextq_u8(prev_input, input, 15);
uint8x16_t b1h = vqtbl1q_u8(t_b1h, vshrq_n_u8(prev1, 4));
uint8x16_t b1l = vqtbl1q_u8(t_b1l, vandq_u8(prev1, mask0f));
uint8x16_t b2h = vqtbl1q_u8(t_b2h, vshrq_n_u8(input, 4));
uint8x16_t sc  = vandq_u8(vandq_u8(b1h, b1l), b2h);

uint8x16_t prev2 = vextq_u8(prev_input, input, 14);
uint8x16_t prev3 = vextq_u8(prev_input, input, 13);
uint8x16_t is_34 = vorrq_u8(vcgeq_u8(prev2, v_e0), vcgeq_u8(prev3, v_f0));
error = vorrq_u8(error, veorq_u8(sc, vandq_u8(is_34, v_80)));`,
  "problems/q4_gemv/kernels/systems/apple_m3_pro_neon_sdot8.c": `// 8-row register-blocked NEON SDOT + stack-cached x_sum8 (34.0 GB/s 1T / 132.7 GB/s 12T)
uint8x16_t q0 = vld1q_u8(w0[b].qs);
int32x4_t a0 = vdotq_s32(vdupq_n_s32(0), vreinterpretq_s8_u8(vandq_u8(q0, mask0f)), x_lo);
a0 = vdotq_s32(a0, vreinterpretq_s8_u8(vshrq_n_u8(q0, 4)), x_hi);
// ... 8 parallel rows reduced via vpaddq_s32 + vcvt_f32_f16 + vfmaq_f32 ...
int32x4_t dots_lo = vsubq_s32(vpaddq_s32(vpaddq_s32(a0, a1), vpaddq_s32(a2, a3)), x_sum8);
acc_lo = vfmaq_f32(acc_lo, vmulq_n_f32(dw_lo, dx), vcvtq_f32_s32(dots_lo));`,
  "problems/varint_decode/kernels/systems/apple_m3_pro_neon_dual16.c": `// Dual-issue 16B SWAR movemask + NEON vqtbl1q_u8 LUT (920.2 Mvals/s, 3.78x)
uint32_t m_lo = (uint32_t)((((w0 & 0x8080808080808080ULL) >> 7) * 0x0102040810204080ULL) >> 56);
uint32_t m_hi = (uint32_t)((((w1 & 0x8080808080808080ULL) >> 7) * 0x0102040810204080ULL) >> 56);
uint32_t m16 = m_lo | (m_hi << 8);
pb_vmeta_t e0 = PB_VMETA[m_lo];
uint32_t m_next = (m16 >> e0.consumed) & 0xFFu;
uint8x16_t sh1 = vaddq_u8(vld1q_u8(PB_VSHUF[m_next]), vdupq_n_u8((uint8_t)e0.consumed));`,
  "problems/u32_intersect/kernels/systems/apple_m3_pro_neon_branchless.c": `// Branchless NEON 4x4 compress-store + adaptive 1:64 galloping (1738.9 Melems/s, 3.17x)
uint32x4_t c0 = vceqq_u32(va, vdupq_laneq_u32(vb, 0));
uint32x4_t c1 = vceqq_u32(va, vdupq_laneq_u32(vb, 1));
uint32x4_t c2 = vceqq_u32(va, vdupq_laneq_u32(vb, 2));
uint32x4_t c3 = vceqq_u32(va, vdupq_laneq_u32(vb, 3));
uint32_t mask = vaddvq_u32(vandq_u32(vorrq_u32(vorrq_u32(c0, c1), vorrq_u32(c2, c3)), bit_weights));
uint32x4_t packed = vreinterpretq_u32_u8(vqtbl1q_u8(vreinterpretq_u8_u32(va), vld1q_u8(PB_SHUF4[mask])));
vst1q_u32(out + k, packed);
k += PB_POPCNT4[mask];`,
  "problems/lz4_block_decode/kernels/systems/apple_m3_pro_wildcopy.c": `// 16B interior wild-copy + memset RLE + guard-page safe tail (12.85 GB/s, 2.92x)
if (__builtin_expect(offset >= 16 && mend + 16 <= oend, 1)) {
    copy16(op, match);
    if (__builtin_expect(match_len > 16, 0)) {
        uint8_t *p = op + 16; const uint8_t *m = match + 16;
        while (p < mend) { copy16(p, m); p += 16; m += 16; }
    }
    op = mend;
}`,
};

/** Read real kernel source excerpt from sibling peakbench-kernels repo if available, else fallback. */
export function loadKernelSnippet(sourcePath: string): string {
  const candidates = [
    path.resolve(process.cwd(), "../../../peakbench-kernels", sourcePath),
    path.resolve(process.cwd(), "../../peakbench-kernels", sourcePath),
  ];
  for (const full of candidates) {
    if (fs.existsSync(full)) {
      try {
        const lines = fs.readFileSync(full, "utf-8").split("\n");
        const slice = lines.slice(0, 36).join("\n");
        return lines.length > 36 ? `${slice}\n// ... (${lines.length} lines total — click "View on GitHub" for full source)` : slice;
      } catch {
        // fallback below
      }
    }
  }
  return (
    FALLBACK_SNIPPETS[sourcePath] ??
    `// Source: https://github.com/tokbench/kernels/blob/main/${sourcePath}\n// Verified under TokBench V0 Guard-Page + Blind Seed Suite.`
  );
}
