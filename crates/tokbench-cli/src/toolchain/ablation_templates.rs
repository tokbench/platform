use crate::error::{CliError, CliResult};
use serde_json::{Value, json};

pub struct AblationScaffold {
    pub abi_function: &'static str,
    pub abi_signature: &'static str,
    pub default_question: &'static str,
    pub regimes_json: Value,
    pub harness_c: String,
    pub scalar_c: String,
}

const HARNESS_PREAMBLE: &str = r#"#if !defined(_WIN32) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#include "tokbench_abi.h"
#include "burst_harness.h"
#include "verifier_common.h"
"#;

const HARNESS_DLOPEN_HELPERS: &str = r#"
#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
typedef HMODULE pb_lib_t;
static inline pb_lib_t pb_dlopen(const char *p) { return LoadLibraryA(p); }
static inline void *pb_dlsym(pb_lib_t l, const char *s) { return (void *)(uintptr_t)GetProcAddress(l, s); }
static inline void pb_dlclose(pb_lib_t l) { if (l) FreeLibrary(l); }
static inline const char *pb_dlerror(void) { return "LoadLibraryA/GetProcAddress failed"; }
#else
#include <dlfcn.h>
typedef void *pb_lib_t;
static inline pb_lib_t pb_dlopen(const char *p) { return dlopen(p, RTLD_NOW | RTLD_LOCAL); }
static inline void *pb_dlsym(pb_lib_t l, const char *s) { return dlsym(l, s); }
static inline void pb_dlclose(pb_lib_t l) { if (l) dlclose(l); }
static inline const char *pb_dlerror(void) { const char *e = dlerror(); return e ? e : "unknown"; }
#endif

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_VARIANTS 32
#define WARMUP_RUNS  4
#define TIMED_ROUNDS 24

static double median_ns(const uint64_t *vals, int n) {
    uint64_t tmp[TIMED_ROUNDS];
    memcpy(tmp, vals, (size_t)n * sizeof(uint64_t));
    qsort(tmp, (size_t)n, sizeof(uint64_t), pb_cmp_u64);
    return (double)tmp[n / 2];
}

static double min_ns(const uint64_t *vals, int n) {
    uint64_t m = UINT64_MAX;
    for (int i = 0; i < n; i++) if (vals[i] < m) m = vals[i];
    return (double)m;
}
"#;

pub fn build_scaffold(problem: &str, ablation: &str) -> CliResult<AblationScaffold> {
    match problem {
        "u32_intersect" => Ok(scaffold_u32_intersect(ablation)),
        "utf8_validate" => Ok(scaffold_utf8_validate(ablation)),
        "varint_decode" => Ok(scaffold_varint_decode(ablation)),
        "q4_gemv" => Ok(scaffold_q4_gemv(ablation)),
        "lz4_block_decode" => Ok(scaffold_lz4_block_decode(ablation)),
        other => Err(CliError::new(format!(
            "unsupported problem `{other}` for `tokbench ablation init` (supported: u32_intersect, utf8_validate, varint_decode, q4_gemv, lz4_block_decode)"
        ))),
    }
}

fn scaffold_u32_intersect(ablation: &str) -> AblationScaffold {
    let harness_c = format!(
        r#"{HARNESS_PREAMBLE}#include "problems/u32_intersect/reference.h"
{HARNESS_DLOPEN_HELPERS}
#define N_ELEMS     65536u
#define NUM_REGIMES 2

typedef size_t (*fn_abl_t)(const uint32_t *, size_t, const uint32_t *, size_t, uint32_t *);
typedef struct {{ const char *name; pb_lib_t lib; fn_abl_t fn; }} variant_t;
typedef struct {{
    const char *name;
    uint32_t max_step;
    size_t n;
    size_t m;
    uint32_t *a;
    uint32_t *b;
    uint32_t *ref;
    size_t ref_k;
}} regime_t;

static void gen_sorted_step(pb_rng_t *rng, uint32_t *arr, size_t n, uint32_t max_step) {{
    uint32_t cur = 1u + (pb_rng_u32(rng) % max_step);
    for (size_t i = 0; i < n; i++) {{
        arr[i] = cur;
        cur += 1u + (pb_rng_u32(rng) % max_step);
    }}
}}

static int verify_case_guarded(
    const variant_t *v, const char *label,
    const uint32_t *a, size_t n,
    const uint32_t *b, size_t m,
    uint32_t *ref
) {{
    size_t cap = (n < m) ? n : m;
    size_t rk = pb_u32_intersect_ref(a, n, b, m, ref);
    for (int gf = 0; gf <= 1; gf++) {{
        pb_guarded_buf_t ga = pb_alloc_guarded_ex(n * sizeof(uint32_t), 4, gf);
        pb_guarded_buf_t gb = pb_alloc_guarded_ex(m * sizeof(uint32_t), 4, gf);
        pb_guarded_buf_t gout = pb_alloc_guarded_ex(cap * sizeof(uint32_t), 4, gf);
        if (n > 0) memcpy(ga.ptr, a, n * sizeof(uint32_t));
        if (m > 0) memcpy(gb.ptr, b, m * sizeof(uint32_t));
        if (cap > 0) memset(gout.ptr, 0x5A, cap * sizeof(uint32_t));
        size_t gk = v->fn((const uint32_t *)ga.ptr, n, (const uint32_t *)gb.ptr, m, (uint32_t *)gout.ptr);
        int ok = (gk == rk) && (rk == 0 || memcmp(gout.ptr, ref, rk * sizeof(uint32_t)) == 0);
        pb_free_guarded(&gout);
        pb_free_guarded(&gb);
        pb_free_guarded(&ga);
        if (!ok) {{
            fprintf(stderr, "VERIFY FAIL [%s] on [%s] (guard_front=%d): got_k=%zu ref_k=%zu\n",
                    v->name, label, gf, gk, rk);
            return 0;
        }}
    }}
    return 1;
}}

static int verify_corners(const variant_t *v) {{
    uint32_t dummy[1] = {{7u}};
    uint32_t ca[] = {{0u, 1u, 255u, 256u, 65535u, 65536u, 0x7FFFFFFFu, 0x80000000u, UINT32_MAX - 1u, UINT32_MAX}};
    uint32_t cb[] = {{0u, 255u, 256u, 65536u, 0x80000000u, UINT32_MAX}};
    uint32_t ref[64];
    if (!verify_case_guarded(v, "empty_both", dummy, 0, dummy, 0, ref)) return 0;
    if (!verify_case_guarded(v, "single_match", dummy, 1, dummy, 1, ref)) return 0;
    if (!verify_case_guarded(v, "corners_u32max", ca, 10, cb, 6, ref)) return 0;
    if (!verify_case_guarded(v, "tail_odd_7x5", ca, 7, cb, 5, ref)) return 0;
    return 1;
}}

int main(int argc, char **argv) {{
    int verify_only = 0, arg_start = 1;
    if (argc >= 2 && strcmp(argv[1], "--verify-only") == 0) {{ verify_only = 1; arg_start = 2; }}
    if (argc <= arg_start) {{ fprintf(stderr, "Usage: harness [--verify-only] name=lib ...\n"); return 2; }}
    pb_pin_pcore();

    int nvar = 0;
    variant_t vars[MAX_VARIANTS];
    for (int i = arg_start; i < argc && nvar < MAX_VARIANTS; i++) {{
        char *eq = strchr(argv[i], '=');
        if (!eq) return 2;
        *eq = '\0';
        pb_lib_t lib = pb_dlopen(eq + 1);
        if (!lib) {{ fprintf(stderr, "FATAL: dlopen failed: %s\n", pb_dlerror()); return 2; }}
        fn_abl_t fn = (fn_abl_t)pb_dlsym(lib, "pb_u32_ablation");
        if (!fn) {{ fprintf(stderr, "FATAL: symbol pb_u32_ablation missing\n"); return 2; }}
        vars[nvar].name = argv[i]; vars[nvar].lib = lib; vars[nvar].fn = fn; nvar++;
    }}

    pb_rng_t rng; pb_rng_init(&rng, 0x50425F5533323039ULL);
    regime_t regs[NUM_REGIMES] = {{
        {{ "dense",  7u,   N_ELEMS, N_ELEMS, NULL, NULL, NULL, 0 }},
        {{ "sparse", 180u, N_ELEMS, N_ELEMS, NULL, NULL, NULL, 0 }},
    }};
    uint32_t *out = (uint32_t *)malloc(N_ELEMS * sizeof(uint32_t));
    for (int r = 0; r < NUM_REGIMES; r++) {{
        regs[r].a = (uint32_t *)malloc(regs[r].n * sizeof(uint32_t));
        regs[r].b = (uint32_t *)malloc(regs[r].m * sizeof(uint32_t));
        regs[r].ref = (uint32_t *)malloc(regs[r].n * sizeof(uint32_t));
        gen_sorted_step(&rng, regs[r].a, regs[r].n, regs[r].max_step);
        gen_sorted_step(&rng, regs[r].b, regs[r].m, regs[r].max_step);
        regs[r].ref_k = pb_u32_intersect_ref(regs[r].a, regs[r].n, regs[r].b, regs[r].m, regs[r].ref);
    }}

    for (int v = 0; v < nvar; v++) {{
        if (!verify_corners(&vars[v])) return 1;
        for (int r = 0; r < NUM_REGIMES; r++) {{
            if (!verify_case_guarded(&vars[v], regs[r].name, regs[r].a, regs[r].n, regs[r].b, regs[r].m, regs[r].ref)) return 1;
        }}
    }}
    if (verify_only) {{
        printf("{{\"verified\": true, \"ablation\": \"{ablation}\", \"variants\": %d}}\n", nvar);
        free(out);
        for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].a); free(regs[r].b); free(regs[r].ref); }}
        for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
        return 0;
    }}

    uint64_t samples[NUM_REGIMES][MAX_VARIANTS][TIMED_ROUNDS];
    for (int r = 0; r < NUM_REGIMES; r++) {{
        for (int w = 0; w < WARMUP_RUNS; w++)
            for (int v = 0; v < nvar; v++) {{
                size_t k = vars[v].fn(regs[r].a, regs[r].n, regs[r].b, regs[r].m, out);
                pb_escape(k ^ (k ? out[k - 1] : 0));
            }}
        for (int rd = 0; rd < TIMED_ROUNDS; rd++)
            for (int idx = 0; idx < nvar; idx++) {{
                int v = (rd & 1) ? (nvar - 1 - idx) : idx;
                uint64_t t0 = pb_now_ns();
                size_t k = vars[v].fn(regs[r].a, regs[r].n, regs[r].b, regs[r].m, out);
                uint64_t t1 = pb_now_ns();
                if (k != regs[r].ref_k) return 1;
                samples[r][v][rd] = t1 - t0;
                pb_escape(k ^ (k ? out[rd % k] : 0));
            }}
    }}

    printf("{{\n  \"ablation\": \"{ablation}\",\n  \"problem\": \"u32_intersect\",\n  \"rounds\": %d,\n  \"regimes\": [\n", TIMED_ROUNDS);
    for (int r = 0; r < NUM_REGIMES; r++) {{
        double ref_p50 = median_ns(samples[r][0], TIMED_ROUNDS);
        printf("    {{\"name\": \"%s\", \"matches\": %zu, \"results\": [\n", regs[r].name, regs[r].ref_k);
        for (int v = 0; v < nvar; v++) {{
            double p50 = median_ns(samples[r][v], TIMED_ROUNDS);
            double pk = min_ns(samples[r][v], TIMED_ROUNDS);
            double ratio = (p50 > 0.0) ? (ref_p50 / p50) : 1.0;
            printf("      {{\"variant\": \"%s\", \"p50_us\": %.2f, \"peak_us\": %.2f, \"ratio_vs_first\": %.3f}}%s\n",
                   vars[v].name, p50 / 1e3, pk / 1e3, ratio, (v + 1 < nvar) ? "," : "");
        }}
        printf("    ]}}%s\n", (r + 1 < NUM_REGIMES) ? "," : "");
    }}
    printf("  ]\n}}\n");

    free(out);
    for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].a); free(regs[r].b); free(regs[r].ref); }}
    for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
    return 0;
}}
"#
    );

    let scalar_c = r#"// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis="Portable C11 two-pointer scalar baseline"
#include "tokbench_abi.h"

PB_EXPORT size_t pb_u32_ablation(
    const uint32_t *a, size_t n,
    const uint32_t *b, size_t m,
    uint32_t *out
) {
    size_t i = 0, j = 0, k = 0;
    while (i < n && j < m) {
        uint32_t va = a[i], vb = b[j];
        if (va == vb) { out[k++] = va; i++; j++; }
        else if (va < vb) { i++; }
        else { j++; }
    }
    return k;
}
"#
    .to_string();

    AblationScaffold {
        abi_function: "pb_u32_ablation",
        abi_signature: "size_t pb_u32_ablation(const uint32_t *a, size_t n, const uint32_t *b, size_t m, uint32_t *out)",
        default_question: "Which isolated u32_intersect strategy performs best across the controlled regimes on this CPU?",
        regimes_json: json!([
            { "name": "dense", "n": 65536, "m": 65536, "max_step": 7 },
            { "name": "sparse", "n": 65536, "m": 65536, "max_step": 180 }
        ]),
        harness_c,
        scalar_c,
    }
}

fn scaffold_utf8_validate(ablation: &str) -> AblationScaffold {
    let harness_c = format!(
        r#"{HARNESS_PREAMBLE}#include "problems/utf8_validate/reference.h"
{HARNESS_DLOPEN_HELPERS}
#define BUF_BYTES   262144u
#define NUM_REGIMES 2

typedef int (*fn_abl_t)(const uint8_t *, size_t);
typedef struct {{ const char *name; pb_lib_t lib; fn_abl_t fn; }} variant_t;
typedef struct {{ const char *name; uint8_t *buf; size_t len; int expected; }} regime_t;

static int verify_case_guarded(const variant_t *v, const char *label, const uint8_t *src, size_t len) {{
    int expected = pb_utf8_validate_ref(src, len);
    for (int gf = 0; gf <= 1; gf++) {{
        pb_guarded_buf_t g = pb_alloc_guarded_ex(len, 1, gf);
        if (len > 0) memcpy(g.ptr, src, len);
        int got = v->fn((const uint8_t *)g.ptr, len) ? 1 : 0;
        pb_free_guarded(&g);
        if (got != expected) {{
            fprintf(stderr, "VERIFY FAIL [%s] on [%s] (guard_front=%d): got=%d expected=%d\n",
                    v->name, label, gf, got, expected);
            return 0;
        }}
    }}
    return 1;
}}

static int verify_corners(const variant_t *v) {{
    const uint8_t ascii[] = "Hello TokBench UTF-8 0123456789!";
    const uint8_t multi[] = {{0xC3, 0xA9, 0xED, 0x95, 0x9C, 0xF0, 0x9F, 0x9A, 0x80}};
    const uint8_t bad_overlong[] = {{0xC0, 0xAF}};
    const uint8_t bad_surrogate[] = {{0xED, 0xA0, 0x80}};
    const uint8_t bad_high[] = {{0xF4, 0x90, 0x80, 0x80}};
    const uint8_t bad_trunc[] = {{0xE2, 0x82}};
    if (!verify_case_guarded(v, "empty", ascii, 0)) return 0;
    if (!verify_case_guarded(v, "ascii", ascii, sizeof(ascii) - 1)) return 0;
    if (!verify_case_guarded(v, "multi_valid", multi, sizeof(multi))) return 0;
    if (!verify_case_guarded(v, "bad_overlong", bad_overlong, sizeof(bad_overlong))) return 0;
    if (!verify_case_guarded(v, "bad_surrogate", bad_surrogate, sizeof(bad_surrogate))) return 0;
    if (!verify_case_guarded(v, "bad_high", bad_high, sizeof(bad_high))) return 0;
    if (!verify_case_guarded(v, "bad_trunc", bad_trunc, sizeof(bad_trunc))) return 0;
    return 1;
}}

int main(int argc, char **argv) {{
    int verify_only = 0, arg_start = 1;
    if (argc >= 2 && strcmp(argv[1], "--verify-only") == 0) {{ verify_only = 1; arg_start = 2; }}
    if (argc <= arg_start) {{ fprintf(stderr, "Usage: harness [--verify-only] name=lib ...\n"); return 2; }}
    pb_pin_pcore();

    int nvar = 0;
    variant_t vars[MAX_VARIANTS];
    for (int i = arg_start; i < argc && nvar < MAX_VARIANTS; i++) {{
        char *eq = strchr(argv[i], '=');
        if (!eq) return 2;
        *eq = '\0';
        pb_lib_t lib = pb_dlopen(eq + 1);
        if (!lib) {{ fprintf(stderr, "FATAL: dlopen failed: %s\n", pb_dlerror()); return 2; }}
        fn_abl_t fn = (fn_abl_t)pb_dlsym(lib, "pb_utf8_ablation");
        if (!fn) {{ fprintf(stderr, "FATAL: symbol pb_utf8_ablation missing\n"); return 2; }}
        vars[nvar].name = argv[i]; vars[nvar].lib = lib; vars[nvar].fn = fn; nvar++;
    }}

    uint64_t st = 0x50425F5554463839ULL;
    regime_t regs[NUM_REGIMES] = {{
        {{ "ascii_dense",  (uint8_t *)malloc(BUF_BYTES), BUF_BYTES, 1 }},
        {{ "multilingual", (uint8_t *)malloc(BUF_BYTES), BUF_BYTES, 1 }},
    }};
    for (size_t i = 0; i < BUF_BYTES; i++) regs[0].buf[i] = (uint8_t)(32u + (i % 95u));
    regs[1].len = pb_utf8_build_corpus(&st, regs[1].buf, BUF_BYTES);

    for (int v = 0; v < nvar; v++) {{
        if (!verify_corners(&vars[v])) return 1;
        for (int r = 0; r < NUM_REGIMES; r++) {{
            if (!verify_case_guarded(&vars[v], regs[r].name, regs[r].buf, regs[r].len)) return 1;
            uint8_t saved = regs[r].buf[regs[r].len - 1];
            regs[r].buf[regs[r].len - 1] = 0xFFu;
            int ok_bad = verify_case_guarded(&vars[v], "corrupt_tail", regs[r].buf, regs[r].len);
            regs[r].buf[regs[r].len - 1] = saved;
            if (!ok_bad) return 1;
        }}
    }}
    if (verify_only) {{
        printf("{{\"verified\": true, \"ablation\": \"{ablation}\", \"variants\": %d}}\n", nvar);
        for (int r = 0; r < NUM_REGIMES; r++) free(regs[r].buf);
        for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
        return 0;
    }}

    uint64_t samples[NUM_REGIMES][MAX_VARIANTS][TIMED_ROUNDS];
    for (int r = 0; r < NUM_REGIMES; r++) {{
        for (int w = 0; w < WARMUP_RUNS; w++)
            for (int v = 0; v < nvar; v++) pb_escape((uint64_t)vars[v].fn(regs[r].buf, regs[r].len));
        for (int rd = 0; rd < TIMED_ROUNDS; rd++)
            for (int idx = 0; idx < nvar; idx++) {{
                int v = (rd & 1) ? (nvar - 1 - idx) : idx;
                uint64_t t0 = pb_now_ns();
                int ok = vars[v].fn(regs[r].buf, regs[r].len);
                uint64_t t1 = pb_now_ns();
                if ((ok ? 1 : 0) != regs[r].expected) return 1;
                samples[r][v][rd] = t1 - t0;
                pb_escape((uint64_t)ok);
            }}
    }}

    printf("{{\n  \"ablation\": \"{ablation}\",\n  \"problem\": \"utf8_validate\",\n  \"rounds\": %d,\n  \"regimes\": [\n", TIMED_ROUNDS);
    for (int r = 0; r < NUM_REGIMES; r++) {{
        double ref_p50 = median_ns(samples[r][0], TIMED_ROUNDS);
        printf("    {{\"name\": \"%s\", \"bytes\": %zu, \"results\": [\n", regs[r].name, regs[r].len);
        for (int v = 0; v < nvar; v++) {{
            double p50 = median_ns(samples[r][v], TIMED_ROUNDS);
            double pk = min_ns(samples[r][v], TIMED_ROUNDS);
            double ratio = (p50 > 0.0) ? (ref_p50 / p50) : 1.0;
            printf("      {{\"variant\": \"%s\", \"p50_us\": %.2f, \"peak_us\": %.2f, \"ratio_vs_first\": %.3f}}%s\n",
                   vars[v].name, p50 / 1e3, pk / 1e3, ratio, (v + 1 < nvar) ? "," : "");
        }}
        printf("    ]}}%s\n", (r + 1 < NUM_REGIMES) ? "," : "");
    }}
    printf("  ]\n}}\n");

    for (int r = 0; r < NUM_REGIMES; r++) free(regs[r].buf);
    for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
    return 0;
}}
"#
    );

    let scalar_c = r#"// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis="Portable C11 RFC 3629 scalar baseline"
#include "tokbench_abi.h"

PB_EXPORT int pb_utf8_ablation(const uint8_t *src, size_t len) {
    size_t i = 0;
    while (i < len) {
        uint8_t b0 = src[i];
        if (b0 <= 0x7Fu) {
            i += 1;
        } else if (b0 >= 0xC2u && b0 <= 0xDFu) {
            if (i + 1 >= len || (src[i + 1] & 0xC0u) != 0x80u) return 0;
            i += 2;
        } else if (b0 == 0xE0u) {
            if (i + 2 >= len || src[i + 1] < 0xA0u || src[i + 1] > 0xBFu || (src[i + 2] & 0xC0u) != 0x80u) return 0;
            i += 3;
        } else if ((b0 >= 0xE1u && b0 <= 0xECu) || (b0 >= 0xEEu && b0 <= 0xEFu)) {
            if (i + 2 >= len || (src[i + 1] & 0xC0u) != 0x80u || (src[i + 2] & 0xC0u) != 0x80u) return 0;
            i += 3;
        } else if (b0 == 0xEDu) {
            if (i + 2 >= len || src[i + 1] < 0x80u || src[i + 1] > 0x9Fu || (src[i + 2] & 0xC0u) != 0x80u) return 0;
            i += 3;
        } else if (b0 == 0xF0u) {
            if (i + 3 >= len || src[i + 1] < 0x90u || src[i + 1] > 0xBFu || (src[i + 2] & 0xC0u) != 0x80u || (src[i + 3] & 0xC0u) != 0x80u) return 0;
            i += 4;
        } else if (b0 >= 0xF1u && b0 <= 0xF3u) {
            if (i + 3 >= len || (src[i + 1] & 0xC0u) != 0x80u || (src[i + 2] & 0xC0u) != 0x80u || (src[i + 3] & 0xC0u) != 0x80u) return 0;
            i += 4;
        } else if (b0 == 0xF4u) {
            if (i + 3 >= len || src[i + 1] < 0x80u || src[i + 1] > 0x8Fu || (src[i + 2] & 0xC0u) != 0x80u || (src[i + 3] & 0xC0u) != 0x80u) return 0;
            i += 4;
        } else {
            return 0;
        }
    }
    return 1;
}
"#
    .to_string();

    AblationScaffold {
        abi_function: "pb_utf8_ablation",
        abi_signature: "int pb_utf8_ablation(const uint8_t *src, size_t len)",
        default_question: "Which isolated utf8_validate strategy (ASCII sprint width, lookup table, unroll depth) performs best on this CPU?",
        regimes_json: json!([
            { "name": "ascii_dense", "bytes": 262144 },
            { "name": "multilingual", "bytes": 262144 }
        ]),
        harness_c,
        scalar_c,
    }
}

fn scaffold_varint_decode(ablation: &str) -> AblationScaffold {
    let harness_c = format!(
        r#"{HARNESS_PREAMBLE}#include "problems/varint_decode/reference.h"
{HARNESS_DLOPEN_HELPERS}
#define N_VALS      65536u
#define NUM_REGIMES 2

typedef size_t (*fn_abl_t)(const uint8_t *, size_t, uint64_t *, size_t);
typedef struct {{ const char *name; pb_lib_t lib; fn_abl_t fn; }} variant_t;
typedef struct {{
    const char *name;
    uint8_t *src;
    size_t src_len;
    uint64_t *ref;
    size_t count;
}} regime_t;

static int verify_case_guarded(
    const variant_t *v, const char *label,
    const uint8_t *src, size_t src_len,
    size_t count, uint64_t *ref
) {{
    size_t r_consumed = pb_varint_decode_ref(src, src_len, ref, count);
    for (int gf = 0; gf <= 1; gf++) {{
        pb_guarded_buf_t gsrc = pb_alloc_guarded_ex(src_len, 1, gf);
        pb_guarded_buf_t gdst = pb_alloc_guarded_ex(count * sizeof(uint64_t), 8, gf);
        if (src_len > 0) memcpy(gsrc.ptr, src, src_len);
        if (count > 0) memset(gdst.ptr, 0x5A, count * sizeof(uint64_t));
        size_t got = v->fn((const uint8_t *)gsrc.ptr, src_len, (uint64_t *)gdst.ptr, count);
        int ok = (got == r_consumed) && (r_consumed == 0 || memcmp(gdst.ptr, ref, count * sizeof(uint64_t)) == 0);
        pb_free_guarded(&gdst);
        pb_free_guarded(&gsrc);
        if (!ok) {{
            fprintf(stderr, "VERIFY FAIL [%s] on [%s] (guard_front=%d): got=%zu ref=%zu\n",
                    v->name, label, gf, got, r_consumed);
            return 0;
        }}
    }}
    return 1;
}}

static int verify_corners(const variant_t *v) {{
    uint64_t ref[8];
    const uint8_t overlong[] = {{0x80, 0x00}};
    const uint8_t max64[] = {{0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01}};
    const uint8_t ovf64[] = {{0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02}};
    const uint8_t trunc[] = {{0x80, 0x80}};
    if (!verify_case_guarded(v, "count_zero", overlong, 2, 0, ref)) return 0;
    if (!verify_case_guarded(v, "overlong_zero", overlong, 2, 1, ref)) return 0;
    if (!verify_case_guarded(v, "u64_max", max64, sizeof(max64), 1, ref)) return 0;
    if (!verify_case_guarded(v, "u64_overflow", ovf64, sizeof(ovf64), 1, ref)) return 0;
    if (!verify_case_guarded(v, "truncated", trunc, sizeof(trunc), 1, ref)) return 0;
    return 1;
}}

int main(int argc, char **argv) {{
    int verify_only = 0, arg_start = 1;
    if (argc >= 2 && strcmp(argv[1], "--verify-only") == 0) {{ verify_only = 1; arg_start = 2; }}
    if (argc <= arg_start) {{ fprintf(stderr, "Usage: harness [--verify-only] name=lib ...\n"); return 2; }}
    pb_pin_pcore();

    int nvar = 0;
    variant_t vars[MAX_VARIANTS];
    for (int i = arg_start; i < argc && nvar < MAX_VARIANTS; i++) {{
        char *eq = strchr(argv[i], '=');
        if (!eq) return 2;
        *eq = '\0';
        pb_lib_t lib = pb_dlopen(eq + 1);
        if (!lib) {{ fprintf(stderr, "FATAL: dlopen failed: %s\n", pb_dlerror()); return 2; }}
        fn_abl_t fn = (fn_abl_t)pb_dlsym(lib, "pb_varint_ablation");
        if (!fn) {{ fprintf(stderr, "FATAL: symbol pb_varint_ablation missing\n"); return 2; }}
        vars[nvar].name = argv[i]; vars[nvar].lib = lib; vars[nvar].fn = fn; nvar++;
    }}

    pb_rng_t rng; pb_rng_init(&rng, 0x50425F5641523039ULL);
    regime_t regs[NUM_REGIMES] = {{
        {{ "small_1_2b",  (uint8_t *)malloc(N_VALS * 10u), 0, (uint64_t *)malloc(N_VALS * sizeof(uint64_t)), N_VALS }},
        {{ "mixed_1_10b", (uint8_t *)malloc(N_VALS * 10u), 0, (uint64_t *)malloc(N_VALS * sizeof(uint64_t)), N_VALS }},
    }};
    for (size_t i = 0; i < N_VALS; i++) {{
        uint64_t r0 = pb_rng_next(&rng);
        uint64_t v0 = (r0 & 3u) ? (r0 & 0x7Fu) : (r0 & 0x3FFFu);
        regs[0].src_len += pb_varint_encode_one(v0, regs[0].src + regs[0].src_len);
        uint64_t r1 = pb_rng_next(&rng);
        unsigned bits = 7u + (unsigned)((r1 % 9u) * 7u);
        uint64_t v1 = (bits >= 64u) ? r1 : (r1 & ((1ULL << bits) - 1ULL));
        regs[1].src_len += pb_varint_encode_one(v1, regs[1].src + regs[1].src_len);
    }}
    uint64_t *dst = (uint64_t *)malloc(N_VALS * sizeof(uint64_t));

    for (int v = 0; v < nvar; v++) {{
        if (!verify_corners(&vars[v])) return 1;
        for (int r = 0; r < NUM_REGIMES; r++) {{
            if (!verify_case_guarded(&vars[v], regs[r].name, regs[r].src, regs[r].src_len, regs[r].count, regs[r].ref)) return 1;
        }}
    }}
    if (verify_only) {{
        printf("{{\"verified\": true, \"ablation\": \"{ablation}\", \"variants\": %d}}\n", nvar);
        free(dst);
        for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].src); free(regs[r].ref); }}
        for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
        return 0;
    }}

    uint64_t samples[NUM_REGIMES][MAX_VARIANTS][TIMED_ROUNDS];
    for (int r = 0; r < NUM_REGIMES; r++) {{
        for (int w = 0; w < WARMUP_RUNS; w++)
            for (int v = 0; v < nvar; v++) {{
                size_t c = vars[v].fn(regs[r].src, regs[r].src_len, dst, regs[r].count);
                pb_escape(c ^ dst[w % regs[r].count]);
            }}
        for (int rd = 0; rd < TIMED_ROUNDS; rd++)
            for (int idx = 0; idx < nvar; idx++) {{
                int v = (rd & 1) ? (nvar - 1 - idx) : idx;
                uint64_t t0 = pb_now_ns();
                size_t c = vars[v].fn(regs[r].src, regs[r].src_len, dst, regs[r].count);
                uint64_t t1 = pb_now_ns();
                if (c != regs[r].src_len) return 1;
                samples[r][v][rd] = t1 - t0;
                pb_escape(c ^ dst[rd % regs[r].count]);
            }}
    }}

    printf("{{\n  \"ablation\": \"{ablation}\",\n  \"problem\": \"varint_decode\",\n  \"rounds\": %d,\n  \"regimes\": [\n", TIMED_ROUNDS);
    for (int r = 0; r < NUM_REGIMES; r++) {{
        double ref_p50 = median_ns(samples[r][0], TIMED_ROUNDS);
        printf("    {{\"name\": \"%s\", \"bytes\": %zu, \"results\": [\n", regs[r].name, regs[r].src_len);
        for (int v = 0; v < nvar; v++) {{
            double p50 = median_ns(samples[r][v], TIMED_ROUNDS);
            double pk = min_ns(samples[r][v], TIMED_ROUNDS);
            double ratio = (p50 > 0.0) ? (ref_p50 / p50) : 1.0;
            printf("      {{\"variant\": \"%s\", \"p50_us\": %.2f, \"peak_us\": %.2f, \"ratio_vs_first\": %.3f}}%s\n",
                   vars[v].name, p50 / 1e3, pk / 1e3, ratio, (v + 1 < nvar) ? "," : "");
        }}
        printf("    ]}}%s\n", (r + 1 < NUM_REGIMES) ? "," : "");
    }}
    printf("  ]\n}}\n");

    free(dst);
    for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].src); free(regs[r].ref); }}
    for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
    return 0;
}}
"#
    );

    let scalar_c = r#"// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis="Portable C11 LEB128 scalar baseline"
#include "tokbench_abi.h"

PB_EXPORT size_t pb_varint_ablation(
    const uint8_t *src, size_t src_len,
    uint64_t *dst, size_t count
) {
    if (count == 0) return 0;
    size_t pos = 0;
    for (size_t i = 0; i < count; i++) {
        uint64_t val = 0;
        unsigned shift = 0;
        for (;;) {
            if (pos >= src_len) return 0;
            uint8_t b = src[pos++];
            if (shift == 63) {
                if (b > 1u) return 0;
                val |= ((uint64_t)b) << 63;
                break;
            }
            val |= ((uint64_t)(b & 0x7Fu)) << shift;
            if ((b & 0x80u) == 0) break;
            shift += 7;
        }
        dst[i] = val;
    }
    return pos;
}
"#
    .to_string();

    AblationScaffold {
        abi_function: "pb_varint_ablation",
        abi_signature: "size_t pb_varint_ablation(const uint8_t *src, size_t src_len, uint64_t *dst, size_t count)",
        default_question: "Which isolated varint_decode strategy (branchless masks, Masked-VByte LUT, multi-stream unroll) performs best on this CPU?",
        regimes_json: json!([
            { "name": "small_1_2b", "count": 65536 },
            { "name": "mixed_1_10b", "count": 65536 }
        ]),
        harness_c,
        scalar_c,
    }
}

fn scaffold_q4_gemv(ablation: &str) -> AblationScaffold {
    let harness_c = format!(
        r#"{HARNESS_PREAMBLE}#include "problems/q4_gemv/reference.h"
{HARNESS_DLOPEN_HELPERS}
#define NUM_REGIMES 2

typedef void (*fn_abl_t)(const pb_q4_0_block_t *, const pb_q8_0_block_t *, float *, size_t, size_t);
typedef struct {{ const char *name; pb_lib_t lib; fn_abl_t fn; }} variant_t;
typedef struct {{
    const char *name;
    size_t rows;
    size_t cols;
    pb_q4_0_block_t *w;
    pb_q8_0_block_t *x;
    float *ref;
}} regime_t;

static void fill_q4_case(pb_rng_t *rng, pb_q4_0_block_t *w, pb_q8_0_block_t *x, size_t rows, size_t cols) {{
    size_t nb = cols / PB_Q4_BLOCK_SIZE;
    for (size_t b = 0; b < nb; b++) {{
        x[b].d = (float)(pb_rng_f64(rng) * 0.25 - 0.125);
        for (int j = 0; j < PB_Q4_BLOCK_SIZE; j++) x[b].qs[j] = (int8_t)((int)(pb_rng_u32(rng) % 255u) - 127);
    }}
    for (size_t i = 0; i < rows * nb; i++) {{
        w[i].d_f16 = pb_fp32_to_fp16((float)(pb_rng_f64(rng) * 0.25 - 0.125));
        for (int j = 0; j < 16; j++) w[i].qs[j] = (uint8_t)(pb_rng_u32(rng) & 0xFFu);
    }}
}}

static int verify_case_guarded(
    const variant_t *v, const char *label,
    const pb_q4_0_block_t *w, const pb_q8_0_block_t *x,
    size_t rows, size_t cols, float *ref
) {{
    size_t nb = cols / PB_Q4_BLOCK_SIZE;
    size_t w_bytes = rows * nb * sizeof(pb_q4_0_block_t);
    size_t x_bytes = nb * sizeof(pb_q8_0_block_t);
    size_t y_bytes = rows * sizeof(float);
    pb_q4_gemv_ref(w, x, ref, rows, cols);
    for (int gf = 0; gf <= 1; gf++) {{
        pb_guarded_buf_t gw = pb_alloc_guarded_ex(w_bytes, 2, gf);
        pb_guarded_buf_t gx = pb_alloc_guarded_ex(x_bytes, 4, gf);
        pb_guarded_buf_t gy = pb_alloc_guarded_ex(y_bytes, 4, gf);
        if (w_bytes > 0) memcpy(gw.ptr, w, w_bytes);
        if (x_bytes > 0) memcpy(gx.ptr, x, x_bytes);
        if (y_bytes > 0) memset(gy.ptr, 0x5A, y_bytes);
        v->fn((const pb_q4_0_block_t *)gw.ptr, (const pb_q8_0_block_t *)gx.ptr, (float *)gy.ptr, rows, cols);
        const float *got = (const float *)gy.ptr;
        int ok = 1;
        for (size_t r = 0; r < rows; r++) {{
            if (!pb_q4_gemv_close(got[r], ref[r])) {{
                fprintf(stderr, "VERIFY FAIL [%s] on [%s] row=%zu (guard_front=%d): got=%g ref=%g\n",
                        v->name, label, r, gf, (double)got[r], (double)ref[r]);
                ok = 0;
                break;
            }}
        }}
        pb_free_guarded(&gy);
        pb_free_guarded(&gx);
        pb_free_guarded(&gw);
        if (!ok) return 0;
    }}
    return 1;
}}

int main(int argc, char **argv) {{
    int verify_only = 0, arg_start = 1;
    if (argc >= 2 && strcmp(argv[1], "--verify-only") == 0) {{ verify_only = 1; arg_start = 2; }}
    if (argc <= arg_start) {{ fprintf(stderr, "Usage: harness [--verify-only] name=lib ...\n"); return 2; }}
    pb_pin_pcore();

    int nvar = 0;
    variant_t vars[MAX_VARIANTS];
    for (int i = arg_start; i < argc && nvar < MAX_VARIANTS; i++) {{
        char *eq = strchr(argv[i], '=');
        if (!eq) return 2;
        *eq = '\0';
        pb_lib_t lib = pb_dlopen(eq + 1);
        if (!lib) {{ fprintf(stderr, "FATAL: dlopen failed: %s\n", pb_dlerror()); return 2; }}
        fn_abl_t fn = (fn_abl_t)pb_dlsym(lib, "pb_q4_gemv_ablation");
        if (!fn) {{ fprintf(stderr, "FATAL: symbol pb_q4_gemv_ablation missing\n"); return 2; }}
        vars[nvar].name = argv[i]; vars[nvar].lib = lib; vars[nvar].fn = fn; nvar++;
    }}

    pb_rng_t rng; pb_rng_init(&rng, 0x50425F51343039ULL);
    regime_t regs[NUM_REGIMES] = {{
        {{ "l2_resident", 256u,  1024u, NULL, NULL, NULL }},
        {{ "streaming",   1024u, 2048u, NULL, NULL, NULL }},
    }};
    size_t max_rows = 1024u;
    float *y = (float *)malloc(max_rows * sizeof(float));
    for (int r = 0; r < NUM_REGIMES; r++) {{
        size_t nb = regs[r].cols / PB_Q4_BLOCK_SIZE;
        regs[r].w = (pb_q4_0_block_t *)malloc(regs[r].rows * nb * sizeof(pb_q4_0_block_t));
        regs[r].x = (pb_q8_0_block_t *)malloc(nb * sizeof(pb_q8_0_block_t));
        regs[r].ref = (float *)malloc(regs[r].rows * sizeof(float));
        fill_q4_case(&rng, regs[r].w, regs[r].x, regs[r].rows, regs[r].cols);
    }}

    for (int v = 0; v < nvar; v++) {{
        if (!verify_case_guarded(&vars[v], "rows_zero", regs[0].w, regs[0].x, 0, 32, regs[0].ref)) return 1;
        if (!verify_case_guarded(&vars[v], "odd_7x96", regs[0].w, regs[0].x, 7, 96, regs[0].ref)) return 1;
        for (int r = 0; r < NUM_REGIMES; r++) {{
            if (!verify_case_guarded(&vars[v], regs[r].name, regs[r].w, regs[r].x, regs[r].rows, regs[r].cols, regs[r].ref)) return 1;
        }}
    }}
    if (verify_only) {{
        printf("{{\"verified\": true, \"ablation\": \"{ablation}\", \"variants\": %d}}\n", nvar);
        free(y);
        for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].w); free(regs[r].x); free(regs[r].ref); }}
        for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
        return 0;
    }}

    uint64_t samples[NUM_REGIMES][MAX_VARIANTS][TIMED_ROUNDS];
    for (int r = 0; r < NUM_REGIMES; r++) {{
        for (int w = 0; w < WARMUP_RUNS; w++)
            for (int v = 0; v < nvar; v++) {{
                vars[v].fn(regs[r].w, regs[r].x, y, regs[r].rows, regs[r].cols);
                pb_escape((uint64_t)(y[0] * 1000.0f));
            }}
        for (int rd = 0; rd < TIMED_ROUNDS; rd++)
            for (int idx = 0; idx < nvar; idx++) {{
                int v = (rd & 1) ? (nvar - 1 - idx) : idx;
                uint64_t t0 = pb_now_ns();
                vars[v].fn(regs[r].w, regs[r].x, y, regs[r].rows, regs[r].cols);
                uint64_t t1 = pb_now_ns();
                samples[r][v][rd] = t1 - t0;
                pb_escape((uint64_t)(y[rd % regs[r].rows] * 1000.0f));
            }}
    }}

    printf("{{\n  \"ablation\": \"{ablation}\",\n  \"problem\": \"q4_gemv\",\n  \"rounds\": %d,\n  \"regimes\": [\n", TIMED_ROUNDS);
    for (int r = 0; r < NUM_REGIMES; r++) {{
        double ref_p50 = median_ns(samples[r][0], TIMED_ROUNDS);
        printf("    {{\"name\": \"%s\", \"rows\": %zu, \"cols\": %zu, \"results\": [\n", regs[r].name, regs[r].rows, regs[r].cols);
        for (int v = 0; v < nvar; v++) {{
            double p50 = median_ns(samples[r][v], TIMED_ROUNDS);
            double pk = min_ns(samples[r][v], TIMED_ROUNDS);
            double ratio = (p50 > 0.0) ? (ref_p50 / p50) : 1.0;
            printf("      {{\"variant\": \"%s\", \"p50_us\": %.2f, \"peak_us\": %.2f, \"ratio_vs_first\": %.3f}}%s\n",
                   vars[v].name, p50 / 1e3, pk / 1e3, ratio, (v + 1 < nvar) ? "," : "");
        }}
        printf("    ]}}%s\n", (r + 1 < NUM_REGIMES) ? "," : "");
    }}
    printf("  ]\n}}\n");

    free(y);
    for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].w); free(regs[r].x); free(regs[r].ref); }}
    for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
    return 0;
}}
"#
    );

    let scalar_c = r#"// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis="Portable C11 scalar Q4_0 x Q8_0 GEMV baseline"
#include "tokbench_abi.h"

PB_EXPORT void pb_q4_gemv_ablation(
    const pb_q4_0_block_t *weights,
    const pb_q8_0_block_t *x,
    float *y,
    size_t rows,
    size_t cols
) {
    const size_t nb = cols / PB_Q4_BLOCK_SIZE;
    for (size_t r = 0; r < rows; r++) {
        const pb_q4_0_block_t *row_w = weights + r * nb;
        float acc = 0.0f;
        for (size_t b = 0; b < nb; b++) {
            float dw = pb_fp16_to_fp32(row_w[b].d_f16);
            float dx = x[b].d;
            int32_t isum = 0;
            for (int j = 0; j < 16; j++) {
                uint8_t packed = row_w[b].qs[j];
                int32_t w0 = (int32_t)(packed & 0x0Fu) - 8;
                int32_t w1 = (int32_t)(packed >> 4) - 8;
                isum += w0 * (int32_t)x[b].qs[j] + w1 * (int32_t)x[b].qs[j + 16];
            }
            acc += dw * dx * (float)isum;
        }
        y[r] = acc;
    }
}
"#
    .to_string();

    AblationScaffold {
        abi_function: "pb_q4_gemv_ablation",
        abi_signature: "void pb_q4_gemv_ablation(const pb_q4_0_block_t *weights, const pb_q8_0_block_t *x, float *y, size_t rows, size_t cols)",
        default_question: "Which isolated q4_gemv blocking/unrolling/unpacking strategy saturates this CPU without register spilling?",
        regimes_json: json!([
            { "name": "l2_resident", "rows": 256, "cols": 1024 },
            { "name": "streaming", "rows": 1024, "cols": 2048 }
        ]),
        harness_c,
        scalar_c,
    }
}

fn scaffold_lz4_block_decode(ablation: &str) -> AblationScaffold {
    let harness_c = format!(
        r#"{HARNESS_PREAMBLE}#include "problems/lz4_block_decode/reference.h"
{HARNESS_DLOPEN_HELPERS}
#define RAW_BYTES   262144u
#define NUM_REGIMES 2

typedef size_t (*fn_abl_t)(const uint8_t *, size_t, uint8_t *, size_t);
typedef struct {{ const char *name; pb_lib_t lib; fn_abl_t fn; }} variant_t;
typedef struct {{
    const char *name;
    uint8_t *comp;
    size_t comp_len;
    uint8_t *raw;
    size_t raw_len;
}} regime_t;

static int verify_case_guarded(
    const variant_t *v, const char *label,
    const uint8_t *src, size_t src_len,
    size_t dst_cap, uint8_t *ref
) {{
    size_t rk = pb_lz4_block_decode_ref(src, src_len, ref, dst_cap);
    for (int gf = 0; gf <= 1; gf++) {{
        pb_guarded_buf_t gsrc = pb_alloc_guarded_ex(src_len, 1, gf);
        pb_guarded_buf_t gdst = pb_alloc_guarded_ex(dst_cap, 1, gf);
        if (src_len > 0) memcpy(gsrc.ptr, src, src_len);
        if (dst_cap > 0) memset(gdst.ptr, 0x5A, dst_cap);
        size_t gk = v->fn((const uint8_t *)gsrc.ptr, src_len, (uint8_t *)gdst.ptr, dst_cap);
        int ok = (gk == rk) && (rk == PB_LZ4_ERR || rk == 0 || memcmp(gdst.ptr, ref, rk) == 0);
        pb_free_guarded(&gdst);
        pb_free_guarded(&gsrc);
        if (!ok) {{
            fprintf(stderr, "VERIFY FAIL [%s] on [%s] (guard_front=%d): got=%zu ref=%zu\n",
                    v->name, label, gf, gk, rk);
            return 0;
        }}
    }}
    return 1;
}}

static int verify_corners(const variant_t *v) {{
    uint8_t ref[64];
    const uint8_t lit_only[] = {{0x40, 'a', 'b', 'c', 'd'}};
    const uint8_t rle1[] = {{0x14, 'Z', 0x01, 0x00, 0x10, '!'}};
    const uint8_t bad_off0[] = {{0x10, 'A', 0x00, 0x00}};
    const uint8_t bad_eof_match[] = {{0x41, 'a', 'b', 'c', 'd'}};
    if (!verify_case_guarded(v, "empty", lit_only, 0, 16, ref)) return 0;
    if (!verify_case_guarded(v, "lit_only", lit_only, sizeof(lit_only), 16, ref)) return 0;
    if (!verify_case_guarded(v, "rle_offset1", rle1, sizeof(rle1), 32, ref)) return 0;
    if (!verify_case_guarded(v, "bad_offset0", bad_off0, sizeof(bad_off0), 16, ref)) return 0;
    if (!verify_case_guarded(v, "bad_eof_match", bad_eof_match, sizeof(bad_eof_match), 16, ref)) return 0;
    if (!verify_case_guarded(v, "dst_overflow", rle1, sizeof(rle1), 4, ref)) return 0;
    return 1;
}}

int main(int argc, char **argv) {{
    int verify_only = 0, arg_start = 1;
    if (argc >= 2 && strcmp(argv[1], "--verify-only") == 0) {{ verify_only = 1; arg_start = 2; }}
    if (argc <= arg_start) {{ fprintf(stderr, "Usage: harness [--verify-only] name=lib ...\n"); return 2; }}
    pb_pin_pcore();

    int nvar = 0;
    variant_t vars[MAX_VARIANTS];
    for (int i = arg_start; i < argc && nvar < MAX_VARIANTS; i++) {{
        char *eq = strchr(argv[i], '=');
        if (!eq) return 2;
        *eq = '\0';
        pb_lib_t lib = pb_dlopen(eq + 1);
        if (!lib) {{ fprintf(stderr, "FATAL: dlopen failed: %s\n", pb_dlerror()); return 2; }}
        fn_abl_t fn = (fn_abl_t)pb_dlsym(lib, "pb_lz4_ablation");
        if (!fn) {{ fprintf(stderr, "FATAL: symbol pb_lz4_ablation missing\n"); return 2; }}
        vars[nvar].name = argv[i]; vars[nvar].lib = lib; vars[nvar].fn = fn; nvar++;
    }}

    uint64_t st = 0x50425F4C5A343039ULL;
    size_t comp_cap = RAW_BYTES + (RAW_BYTES / 16u) + 1024u;
    regime_t regs[NUM_REGIMES] = {{
        {{ "mixed_256k",    (uint8_t *)malloc(comp_cap), 0, (uint8_t *)malloc(RAW_BYTES), RAW_BYTES }},
        {{ "short_overlap", (uint8_t *)malloc(comp_cap), 0, (uint8_t *)malloc(RAW_BYTES / 2u), RAW_BYTES / 2u }},
    }};
    pb_lz4_build_corpus(&st, regs[0].raw, regs[0].raw_len);
    regs[0].comp_len = pb_lz4_block_encode_ref(regs[0].raw, regs[0].raw_len, regs[0].comp, comp_cap);
    for (size_t i = 0; i < regs[1].raw_len; i++) regs[1].raw[i] = (uint8_t)('a' + ((i / 3u) % 4u));
    regs[1].comp_len = pb_lz4_block_encode_ref(regs[1].raw, regs[1].raw_len, regs[1].comp, comp_cap);
    uint8_t *dst = (uint8_t *)malloc(RAW_BYTES);
    uint8_t *ref = (uint8_t *)malloc(RAW_BYTES);

    for (int v = 0; v < nvar; v++) {{
        if (!verify_corners(&vars[v])) return 1;
        for (int r = 0; r < NUM_REGIMES; r++) {{
            if (!verify_case_guarded(&vars[v], regs[r].name, regs[r].comp, regs[r].comp_len, regs[r].raw_len, ref)) return 1;
        }}
    }}
    if (verify_only) {{
        printf("{{\"verified\": true, \"ablation\": \"{ablation}\", \"variants\": %d}}\n", nvar);
        free(dst); free(ref);
        for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].comp); free(regs[r].raw); }}
        for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
        return 0;
    }}

    uint64_t samples[NUM_REGIMES][MAX_VARIANTS][TIMED_ROUNDS];
    for (int r = 0; r < NUM_REGIMES; r++) {{
        for (int w = 0; w < WARMUP_RUNS; w++)
            for (int v = 0; v < nvar; v++) {{
                size_t k = vars[v].fn(regs[r].comp, regs[r].comp_len, dst, regs[r].raw_len);
                pb_escape(k ^ dst[w % regs[r].raw_len]);
            }}
        for (int rd = 0; rd < TIMED_ROUNDS; rd++)
            for (int idx = 0; idx < nvar; idx++) {{
                int v = (rd & 1) ? (nvar - 1 - idx) : idx;
                uint64_t t0 = pb_now_ns();
                size_t k = vars[v].fn(regs[r].comp, regs[r].comp_len, dst, regs[r].raw_len);
                uint64_t t1 = pb_now_ns();
                if (k != regs[r].raw_len) return 1;
                samples[r][v][rd] = t1 - t0;
                pb_escape(k ^ dst[rd % regs[r].raw_len]);
            }}
    }}

    printf("{{\n  \"ablation\": \"{ablation}\",\n  \"problem\": \"lz4_block_decode\",\n  \"rounds\": %d,\n  \"regimes\": [\n", TIMED_ROUNDS);
    for (int r = 0; r < NUM_REGIMES; r++) {{
        double ref_p50 = median_ns(samples[r][0], TIMED_ROUNDS);
        printf("    {{\"name\": \"%s\", \"raw_bytes\": %zu, \"results\": [\n", regs[r].name, regs[r].raw_len);
        for (int v = 0; v < nvar; v++) {{
            double p50 = median_ns(samples[r][v], TIMED_ROUNDS);
            double pk = min_ns(samples[r][v], TIMED_ROUNDS);
            double ratio = (p50 > 0.0) ? (ref_p50 / p50) : 1.0;
            printf("      {{\"variant\": \"%s\", \"p50_us\": %.2f, \"peak_us\": %.2f, \"ratio_vs_first\": %.3f}}%s\n",
                   vars[v].name, p50 / 1e3, pk / 1e3, ratio, (v + 1 < nvar) ? "," : "");
        }}
        printf("    ]}}%s\n", (r + 1 < NUM_REGIMES) ? "," : "");
    }}
    printf("  ]\n}}\n");

    free(dst); free(ref);
    for (int r = 0; r < NUM_REGIMES; r++) {{ free(regs[r].comp); free(regs[r].raw); }}
    for (int v = 0; v < nvar; v++) pb_dlclose(vars[v].lib);
    return 0;
}}
"#
    );

    let scalar_c = r#"// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis="Portable C11 scalar LZ4 raw block decoder baseline"
#include "tokbench_abi.h"
#include <string.h>

PB_EXPORT size_t pb_lz4_ablation(
    const uint8_t *src, size_t src_len,
    uint8_t *dst, size_t dst_cap
) {
    if (src_len == 0) return 0;
    size_t ip = 0, op = 0;
    while (ip < src_len) {
        uint8_t token = src[ip++];
        size_t lit_len = (size_t)(token >> 4);
        if (lit_len == 15) {
            uint8_t s;
            do {
                if (ip >= src_len) return PB_LZ4_ERR;
                s = src[ip++];
                if (lit_len > SIZE_MAX - 255) return PB_LZ4_ERR;
                lit_len += s;
            } while (s == 255);
        }
        if (lit_len > src_len - ip || lit_len > dst_cap - op) return PB_LZ4_ERR;
        if (lit_len > 0) {
            memcpy(dst + op, src + ip, lit_len);
            ip += lit_len;
            op += lit_len;
        }
        if (ip == src_len) {
            return ((token & 0x0Fu) == 0) ? op : PB_LZ4_ERR;
        }
        if (src_len - ip < 2) return PB_LZ4_ERR;
        size_t offset = (size_t)src[ip] | ((size_t)src[ip + 1] << 8);
        ip += 2;
        if (offset == 0 || offset > op) return PB_LZ4_ERR;
        size_t match_len = (size_t)(token & 0x0Fu) + 4u;
        if ((token & 0x0Fu) == 15u) {
            uint8_t s;
            do {
                if (ip >= src_len) return PB_LZ4_ERR;
                s = src[ip++];
                if (match_len > SIZE_MAX - 255) return PB_LZ4_ERR;
                match_len += s;
            } while (s == 255);
        }
        if (match_len > dst_cap - op) return PB_LZ4_ERR;
        size_t match_pos = op - offset;
        for (size_t k = 0; k < match_len; k++) {
            dst[op++] = dst[match_pos + k];
        }
    }
    return op;
}
"#
    .to_string();

    AblationScaffold {
        abi_function: "pb_lz4_ablation",
        abi_signature: "size_t pb_lz4_ablation(const uint8_t *src, size_t src_len, uint8_t *dst, size_t dst_cap)",
        default_question: "Which isolated lz4_block_decode wildcopy / short-offset overlap strategy performs best on this CPU?",
        regimes_json: json!([
            { "name": "mixed_256k", "raw_bytes": 262144 },
            { "name": "short_overlap", "raw_bytes": 131072 }
        ]),
        harness_c,
        scalar_c,
    }
}
