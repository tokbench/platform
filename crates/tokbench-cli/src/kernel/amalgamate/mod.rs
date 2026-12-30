//! Single-header amalgamation orchestration, variant selection, and stb-style CPU dispatch emission.

mod abi;
mod c_lexer;
mod namespace;

pub use abi::load_problem_abi_function;

use abi::{AbiSignature, extract_abi_shared_defs, parse_abi_signature};
use crate::error::{CliError, CliResult};
use crate::kernel::meta::{KernelMeta, KernelTier, parse_or_infer_meta};
use crate::kernel::repo::KernelsRepo;
use namespace::namespace_kernel_source;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct AmalgamatedVariantInfo {
    pub id: String,
    pub kernel: String,
    pub arch: String,
    pub requires: Vec<String>,
    pub target: String,
    pub board_champion: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AmalgamateProblemReport {
    pub problem: String,
    pub abi_function: String,
    pub output: String,
    pub bytes: usize,
    pub in_sync: bool,
    pub variants: Vec<AmalgamatedVariantInfo>,
}

#[derive(Debug, Clone)]
struct VariantSpec {
    id: String,
    kernel_name: String,
    arch: String,
    requires: Vec<String>,
    target: String,
    board_champion: bool,
    src: String,
}

type BucketKey = (String, Vec<String>);

struct BucketCandidate {
    is_champ: bool,
    fname: String,
    meta: KernelMeta,
    src: String,
}

/// Amalgamates a single problem into `out_dir/tokbench_<problem>.h` (or verifies byte-for-byte
/// sync when `check_only == true`).
pub fn amalgamate_problem(
    repo: &KernelsRepo,
    problem: &str,
    out_dir: &Path,
    check_only: bool,
    include_untracked: bool,
) -> CliResult<AmalgamateProblemReport> {
    let abi_fn = load_problem_abi_function(repo, problem)?;
    let abi_path = repo.abi_header_path();
    let abi_src = fs::read_to_string(&abi_path)
        .map_err(|e| CliError::new(format!("read {}: {e}", abi_path.display())))?
        .replace("\r\n", "\n");
    let sig = parse_abi_signature(&abi_src, &abi_fn)?;

    let board_champs = load_board_champions(repo);
    let tracked = if include_untracked {
        None
    } else {
        repo.git_tracked_files()
    };
    let variants = select_variants(repo, problem, &board_champs, tracked.as_ref())?;
    let content = render_header(problem, &sig, &abi_src, &variants);

    let out_path = out_dir.join(format!("tokbench_{problem}.h"));
    let in_sync = if check_only {
        match fs::read_to_string(&out_path) {
            Ok(existing) => existing.replace("\r\n", "\n") == content,
            Err(_) => false,
        }
    } else {
        fs::create_dir_all(out_dir)
            .map_err(|e| CliError::new(format!("mkdir {}: {e}", out_dir.display())))?;
        fs::write(&out_path, &content)
            .map_err(|e| CliError::new(format!("write {}: {e}", out_path.display())))?;
        true
    };

    let rel_out = repo.relative_slash(&out_path);
    let var_infos = variants
        .into_iter()
        .map(|v| AmalgamatedVariantInfo {
            id: v.id,
            kernel: v.kernel_name,
            arch: v.arch,
            requires: v.requires,
            target: v.target,
            board_champion: v.board_champion,
        })
        .collect();

    Ok(AmalgamateProblemReport {
        problem: problem.to_string(),
        abi_function: abi_fn,
        output: rel_out,
        bytes: content.len(),
        in_sync,
        variants: var_infos,
    })
}

/// Generates a dual-copy smoke-test header embedding `candidate` TWICE under distinct namespace
/// prefixes alongside `baseline.c`. Any leaked file-scope symbol, typedef, tag, enum constant,
/// or macro deterministically triggers a compile-time collision when compiled with `-c`.
pub fn render_verify_smoke_header(
    repo: &KernelsRepo,
    problem: &str,
    candidate_path: &Path,
    candidate_meta: &KernelMeta,
    candidate_src: &str,
) -> CliResult<String> {
    let abi_fn = load_problem_abi_function(repo, problem)?;
    let abi_path = repo.abi_header_path();
    let abi_src = fs::read_to_string(&abi_path)
        .map_err(|e| CliError::new(format!("read {}: {e}", abi_path.display())))?
        .replace("\r\n", "\n");
    let sig = parse_abi_signature(&abi_src, &abi_fn)?;

    let base_path = repo.baseline_path(problem)?;
    let base_src = fs::read_to_string(&base_path)
        .map_err(|e| CliError::new(format!("read {}: {e}", base_path.display())))?
        .replace("\r\n", "\n");

    let kname = candidate_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("candidate.c")
        .to_string();
    let base_tag = variant_tag(&candidate_meta.arch, &candidate_meta.requires);

    let variants = vec![
        VariantSpec {
            id: base_tag.clone(),
            kernel_name: kname.clone(),
            arch: candidate_meta.arch.clone(),
            requires: candidate_meta.requires.clone(),
            target: candidate_meta.target.clone(),
            board_champion: true,
            src: candidate_src.to_string(),
        },
        VariantSpec {
            id: format!("{base_tag}_dup"),
            kernel_name: kname,
            arch: candidate_meta.arch.clone(),
            requires: candidate_meta.requires.clone(),
            target: candidate_meta.target.clone(),
            board_champion: false,
            src: candidate_src.to_string(),
        },
        VariantSpec {
            id: "generic".into(),
            kernel_name: "baseline.c".into(),
            arch: "any".into(),
            requires: Vec::new(),
            target: "generic".into(),
            board_champion: false,
            src: base_src,
        },
    ];

    Ok(render_header(problem, &sig, &abi_src, &variants))
}

pub fn resolve_out_dir(repo: &KernelsRepo, out_dir: Option<&Path>) -> PathBuf {
    match out_dir {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => std::env::current_dir()
            .map(|cwd| cwd.join(p))
            .unwrap_or_else(|_| repo.root().join(p)),
        None => repo.dist_dir(),
    }
}

/* ---- Variant Selection ---- */

fn load_board_champions(repo: &KernelsRepo) -> HashMap<String, HashSet<String>> {
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    let Ok(raw) = fs::read_to_string(repo.records_path()) else {
        return out;
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return out;
    };
    let Some(chips) = doc.get("chips").and_then(|v| v.as_array()) else {
        return out;
    };
    for chip in chips {
        if let Some(records) = chip.get("records").and_then(|r| r.as_object()) {
            for (prob, rec) in records {
                if let Some(k) = rec.get("kernel").and_then(|v| v.as_str()) {
                    out.entry(prob.clone()).or_default().insert(k.to_string());
                }
            }
        }
    }
    out
}

fn variant_tag(arch: &str, requires: &[String]) -> String {
    if requires.is_empty() {
        format!("{arch}_base")
    } else {
        format!("{arch}_{}", requires.join("_"))
    }
}

fn select_variants(
    repo: &KernelsRepo,
    problem: &str,
    board_champs: &HashMap<String, HashSet<String>>,
    tracked_files: Option<&HashSet<String>>,
) -> CliResult<Vec<VariantSpec>> {
    let champs = board_champs.get(problem);
    let mut buckets: BTreeMap<BucketKey, Vec<BucketCandidate>> = BTreeMap::new();

    for (kp, tier) in repo.list_kernel_files(problem, Some(KernelTier::Systems))? {
        if tier != KernelTier::Systems {
            continue;
        }
        if let Some(tracked) = tracked_files {
            let rel = repo.relative_slash(&kp);
            if !tracked.contains(&rel) {
                continue;
            }
        }
        let fname = kp
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.c")
            .to_string();
        let src = fs::read_to_string(&kp)
            .map_err(|e| CliError::new(format!("read {}: {e}", kp.display())))?
            .replace("\r\n", "\n");
        let meta = parse_or_infer_meta(&kp, &src, KernelTier::Systems);
        let is_champ = champs.map(|s| s.contains(&fname)).unwrap_or(false);
        let key = (meta.arch.clone(), meta.requires.clone());
        buckets.entry(key).or_default().push(BucketCandidate {
            is_champ,
            fname,
            meta,
            src,
        });
    }

    let mut bucket_entries: Vec<(BucketKey, Vec<BucketCandidate>)> = buckets.into_iter().collect();
    bucket_entries.sort_by(|(ka, _), (kb, _)| {
        kb.1.len()
            .cmp(&ka.1.len())
            .then_with(|| ka.0.cmp(&kb.0))
            .then_with(|| ka.1.cmp(&kb.1))
    });

    let mut selected = Vec::new();
    for ((arch, reqs), mut items) in bucket_entries {
        items.sort_by(|a, b| b.is_champ.cmp(&a.is_champ).then_with(|| a.fname.cmp(&b.fname)));
        let chosen = items.remove(0);
        selected.push(VariantSpec {
            id: variant_tag(&arch, &reqs),
            kernel_name: chosen.fname,
            arch,
            requires: reqs,
            target: chosen.meta.target,
            board_champion: chosen.is_champ,
            src: chosen.src,
        });
    }

    let base_path = repo.baseline_path(problem)?;
    let base_src = fs::read_to_string(&base_path)
        .map_err(|e| CliError::new(format!("read {}: {e}", base_path.display())))?
        .replace("\r\n", "\n");
    selected.push(VariantSpec {
        id: "generic".into(),
        kernel_name: "baseline.c".into(),
        arch: "any".into(),
        requires: Vec::new(),
        target: "generic".into(),
        board_champion: false,
        src: base_src,
    });

    Ok(selected)
}

/* ---- Architecture Guards & stb-Style Single-Header Renderer ---- */

fn arch_guard_for(arch: &str, requires: &[String]) -> (String, &'static str, String) {
    match arch {
        "arm64" => {
            let mut conds = vec!["(defined(__aarch64__) || defined(_M_ARM64))".to_string()];
            for r in requires {
                let guard = match r.as_str() {
                    "neon" => "defined(__ARM_NEON)",
                    "fp16" => "defined(__ARM_FEATURE_FP16_VECTOR_ARITHMETIC)",
                    "dotprod" => "defined(__ARM_FEATURE_DOTPROD)",
                    "i8mm" => "defined(__ARM_FEATURE_MATMUL_INT8)",
                    "bf16" => "defined(__ARM_FEATURE_BF16_VECTOR_ARITHMETIC)",
                    "sve" => "defined(__ARM_FEATURE_SVE)",
                    "sve2" => "defined(__ARM_FEATURE_SVE2)",
                    "sme" => "defined(__ARM_FEATURE_SME)",
                    "sme2" => "defined(__ARM_FEATURE_SME2)",
                    "crc32" => "defined(__ARM_FEATURE_CRC32)",
                    "aes" => "defined(__ARM_FEATURE_AES)",
                    "pmull" => "(defined(__ARM_FEATURE_CRYPTO) || defined(__ARM_FEATURE_AES))",
                    "sha2" => "(defined(__ARM_FEATURE_SHA2) || defined(__ARM_FEATURE_CRYPTO))",
                    "sha3" => "defined(__ARM_FEATURE_SHA3)",
                    "sha512" => "defined(__ARM_FEATURE_SHA512)",
                    "lse" => "defined(__ARM_FEATURE_ATOMICS)",
                    "rcpc" => "defined(__ARM_FEATURE_RCPC)",
                    _ => "0",
                };
                if !conds.iter().any(|c| c == guard) {
                    conds.push(guard.to_string());
                }
            }
            (format!("#if {}", conds.join(" && ")), "#endif", String::new())
        }
        "x86_64" => {
            let mut gcc_targets = Vec::new();
            for r in requires {
                let mapped = match r.as_str() {
                    "sse4_2" => Some("sse4.2"),
                    "popcnt" => Some("popcnt"),
                    "aes" => Some("aes"),
                    "pclmulqdq" => Some("pclmul"),
                    "sha" => Some("sha"),
                    "avx" => Some("avx"),
                    "avx2" => Some("avx2"),
                    "fma" => Some("fma"),
                    "bmi1" => Some("bmi"),
                    "bmi2" => Some("bmi2"),
                    "avx_vnni" => Some("avxvnni"),
                    "avx512f" => Some("avx512f"),
                    "avx512bw" => Some("avx512bw"),
                    "avx512cd" => Some("avx512cd"),
                    "avx512dq" => Some("avx512dq"),
                    "avx512vl" => Some("avx512vl"),
                    "avx512vnni" => Some("avx512vnni"),
                    "avx512vbmi" => Some("avx512vbmi"),
                    "avx512vbmi2" => Some("avx512vbmi2"),
                    "avx512vpopcntdq" => Some("avx512vpopcntdq"),
                    "avx512bf16" => Some("avx512bf16"),
                    _ => None,
                };
                if let Some(t) = mapped {
                    gcc_targets.push(t);
                }
            }
            let attr = if gcc_targets.is_empty() {
                String::new()
            } else {
                format!("TOKBENCH_TARGET_ATTR(\"{}\")", gcc_targets.join(","))
            };
            (
                "#if (defined(__x86_64__) || defined(_M_X64))".into(),
                "#endif",
                attr,
            )
        }
        "riscv64" => {
            let mut conds = vec!["(defined(__riscv) && (__riscv_xlen == 64))".to_string()];
            if requires.iter().any(|r| r == "rvv") {
                conds.push("defined(__riscv_vector)".into());
            }
            (format!("#if {}", conds.join(" && ")), "#endif", String::new())
        }
        _ => (String::new(), "", String::new()),
    }
}

fn runtime_condition_for(arch: &str, requires: &[String]) -> String {
    if arch == "x86_64" && !requires.is_empty() {
        let checks: Vec<String> = requires
            .iter()
            .map(|r| {
                let cpu_tok = match r.as_str() {
                    "sse4_2" => "sse4.2",
                    "bmi1" => "bmi",
                    "pclmulqdq" => "pclmul",
                    "avx_vnni" => "avxvnni",
                    other => other,
                };
                format!("tokbench_x86_has(\"{cpu_tok}\")")
            })
            .collect();
        checks.join(" && ")
    } else {
        "1".to_string()
    }
}

fn emit_x86_runtime_probe(parts: &mut Vec<String>) {
    parts.extend(
        [
            "#if defined(__x86_64__) || defined(_M_X64)",
            "#if defined(_WIN32) || defined(_MSC_VER)",
            "#include <intrin.h>",
            "static TOKBENCH_TARGET_ATTR(\"xsave\") unsigned long long tokbench_xgetbv0(void) {",
            "    return _xgetbv(0);",
            "}",
            "static inline int tokbench_x86_has(const char *feat) {",
            "    int r0[4] = {0, 0, 0, 0};",
            "    __cpuid(r0, 0);",
            "    int max_leaf = r0[0];",
            "    if (max_leaf < 1) return 0;",
            "    int r1[4] = {0, 0, 0, 0};",
            "    __cpuid(r1, 1);",
            "    int osxsave = (r1[2] & (1 << 27)) != 0;",
            "    int avx = (r1[2] & (1 << 28)) != 0;",
            "    unsigned long long xcr0 = (osxsave && avx) ? tokbench_xgetbv0() : 0ULL;",
            "    int os_avx = osxsave && avx && ((xcr0 & 0x6ULL) == 0x6ULL);",
            "    int os_avx512 = os_avx && ((xcr0 & 0xE6ULL) == 0xE6ULL);",
            "    if (strcmp(feat, \"sse4.2\") == 0) return (r1[2] & (1 << 20)) != 0;",
            "    if (strcmp(feat, \"popcnt\") == 0) return (r1[2] & (1 << 23)) != 0;",
            "    if (strcmp(feat, \"aes\") == 0) return (r1[2] & (1 << 25)) != 0;",
            "    if (strcmp(feat, \"pclmul\") == 0) return (r1[2] & (1 << 1)) != 0;",
            "    if (strcmp(feat, \"avx\") == 0) return os_avx;",
            "    if (strcmp(feat, \"fma\") == 0) return os_avx && ((r1[2] & (1 << 12)) != 0);",
            "    if (max_leaf < 7) return 0;",
            "    int r7[4] = {0, 0, 0, 0};",
            "    __cpuidex(r7, 7, 0);",
            "    if (strcmp(feat, \"bmi\") == 0) return (r7[1] & (1 << 3)) != 0;",
            "    if (strcmp(feat, \"avx2\") == 0) return os_avx && ((r7[1] & (1 << 5)) != 0);",
            "    if (strcmp(feat, \"bmi2\") == 0) return (r7[1] & (1 << 8)) != 0;",
            "    if (strcmp(feat, \"sha\") == 0) return (r7[1] & (1 << 29)) != 0;",
            "    if (strcmp(feat, \"avx512f\") == 0) return os_avx512 && ((r7[1] & (1 << 16)) != 0);",
            "    if (strcmp(feat, \"avx512dq\") == 0) return os_avx512 && ((r7[1] & (1 << 17)) != 0);",
            "    if (strcmp(feat, \"avx512cd\") == 0) return os_avx512 && ((r7[1] & (1 << 28)) != 0);",
            "    if (strcmp(feat, \"avx512bw\") == 0) return os_avx512 && ((r7[1] & (1 << 30)) != 0);",
            "    if (strcmp(feat, \"avx512vl\") == 0) return os_avx512 && ((r7[1] & (1 << 31)) != 0);",
            "    if (strcmp(feat, \"avx512vbmi\") == 0) return os_avx512 && ((r7[2] & (1 << 1)) != 0);",
            "    if (strcmp(feat, \"avx512vbmi2\") == 0) return os_avx512 && ((r7[2] & (1 << 6)) != 0);",
            "    if (strcmp(feat, \"avx512vnni\") == 0) return os_avx512 && ((r7[2] & (1 << 11)) != 0);",
            "    if (strcmp(feat, \"avx512vpopcntdq\") == 0) return os_avx512 && ((r7[2] & (1 << 14)) != 0);",
            "    return 0;",
            "}",
            "#elif defined(__GNUC__) || defined(__clang__)",
            "static inline int tokbench_x86_has(const char *feat) {",
            "    __builtin_cpu_init();",
        ]
        .into_iter()
        .map(String::from),
    );
    for feat in [
        "avx512f",
        "avx512bw",
        "avx512dq",
        "avx512cd",
        "avx512vl",
        "avx512vbmi",
        "avx512vbmi2",
        "avx512vnni",
        "avx512vpopcntdq",
        "avx2",
        "avx",
        "bmi",
        "bmi2",
        "fma",
        "sse4.2",
        "popcnt",
        "aes",
        "pclmul",
        "sha",
    ] {
        parts.push(format!(
            "    if (strcmp(feat, \"{feat}\") == 0) return __builtin_cpu_supports(\"{feat}\");"
        ));
    }
    parts.extend(
        [
            "    return 0;",
            "}",
            "#else",
            "static inline int tokbench_x86_has(const char *feat) { (void)feat; return 0; }",
            "#endif",
            "#endif",
            "",
        ]
        .into_iter()
        .map(String::from),
    );
}

fn render_header(
    problem: &str,
    sig: &AbiSignature,
    abi_header_src: &str,
    variants: &[VariantSpec],
) -> String {
    let abi_fn = &sig.fn_name;
    let ret = &sig.ret_type;
    let params = &sig.params;
    let call_args = &sig.call_args;
    let guard = format!("TOKBENCH_SINGLE_{}_H", problem.to_ascii_uppercase());
    let abi_defs = extract_abi_shared_defs(abi_header_src);

    let mut parts: Vec<String> = Vec::new();
    parts.push("/* AUTO-GENERATED by tokbench amalgamate — DO NOT EDIT BY HAND.".into());
    parts.push(format!(
        " * TokBench Single-Header Distribution for `{problem}` (Spec v1.0)"
    ));
    parts.push(format!(" * Embedded variants ({}):", variants.len()));
    for v in variants {
        parts.push(format!(
            " *   - {:22} <- {} (target={})",
            v.id, v.kernel_name, v.target
        ));
    }
    parts.extend(
        [
            " *",
            " * Usage:",
            " *   In ONE .c/.cpp translation unit:",
            " *     #define TOKBENCH_IMPLEMENTATION",
        ]
        .into_iter()
        .map(String::from),
    );
    parts.push(format!(" *     #include \"tokbench_{problem}.h\""));
    parts.push(" *   In all other files, simply #include the header.".into());
    parts.push(" */".into());
    parts.push(format!("#ifndef {guard}"));
    parts.push(format!("#define {guard}"));
    parts.push(String::new());
    parts.push("#ifndef TOKBENCH_ABI_H".into());
    parts.push("#define TOKBENCH_ABI_H".into());
    parts.push(abi_defs);
    parts.push("#endif /* TOKBENCH_ABI_H */".into());
    parts.push(String::new());
    parts.push("#ifdef __cplusplus".into());
    parts.push("extern \"C\" {".into());
    parts.push("#endif".into());
    parts.push(format!("PB_EXPORT const char *{abi_fn}_active_variant(void);"));
    parts.push("#ifdef __cplusplus".into());
    parts.push("}".into());
    parts.push("#endif".into());
    parts.push(String::new());
    parts.push("#ifdef TOKBENCH_IMPLEMENTATION".into());
    parts.push(String::new());
    parts.push("#include <string.h>".into());
    parts.push("#if defined(__GNUC__) || defined(__clang__)".into());
    parts.push("#define TOKBENCH_TARGET_ATTR(x) __attribute__((target(x)))".into());
    parts.push("#else".into());
    parts.push("#define TOKBENCH_TARGET_ATTR(x)".into());
    parts.push("#endif".into());
    parts.push(String::new());

    emit_x86_runtime_probe(&mut parts);

    for (idx, v) in variants.iter().enumerate() {
        let variant_sym = format!("{abi_fn}__{}", v.id);
        let prefix = format!("tb_{problem}_{idx}_");
        let (ifdef_open, ifdef_close, target_attr) = arch_guard_for(&v.arch, &v.requires);
        let code = namespace_kernel_source(&v.src, abi_fn, &variant_sym, &prefix, &target_attr);
        parts.push(format!("/* --- Variant: {} ({}) --- */", v.id, v.kernel_name));
        if !ifdef_open.is_empty() {
            parts.push(ifdef_open);
        }
        parts.push(code);
        if !ifdef_close.is_empty() {
            parts.push(ifdef_close.into());
        }
        parts.push(String::new());
    }

    let fn_typedef = format!("tb_{problem}_fn_t");
    parts.push(format!("typedef {ret} (*{fn_typedef})({params});"));
    parts.push(format!("static {fn_typedef} tb_{problem}_resolved_fn = NULL;"));
    parts.push(format!(
        "static const char *tb_{problem}_resolved_name = \"unresolved\";"
    ));
    parts.push(String::new());
    parts.push(format!(
        "static {fn_typedef} tb_{problem}_select_impl(void) {{"
    ));
    for v in variants {
        if v.id == "generic" {
            continue;
        }
        let variant_sym = format!("{abi_fn}__{}", v.id);
        let (ifdef_open, ifdef_close, _) = arch_guard_for(&v.arch, &v.requires);
        let rt_cond = runtime_condition_for(&v.arch, &v.requires);
        if !ifdef_open.is_empty() {
            parts.push(ifdef_open);
        }
        parts.push(format!("    if ({rt_cond}) {{"));
        parts.push(format!(
            "        tb_{problem}_resolved_name = \"{} ({})\";",
            v.id, v.kernel_name
        ));
        parts.push(format!("        return {variant_sym};"));
        parts.push("    }".into());
        if !ifdef_close.is_empty() {
            parts.push(ifdef_close.into());
        }
    }
    parts.push(format!(
        "    tb_{problem}_resolved_name = \"generic (baseline.c)\";"
    ));
    parts.push(format!("    return {abi_fn}__generic;"));
    parts.push("}".into());
    parts.push(String::new());
    parts.push(format!("const char *{abi_fn}_active_variant(void) {{"));
    parts.push(format!(
        "    if (!tb_{problem}_resolved_fn) tb_{problem}_resolved_fn = tb_{problem}_select_impl();"
    ));
    parts.push(format!("    return tb_{problem}_resolved_name;"));
    parts.push("}".into());
    parts.push(String::new());
    parts.push(format!("{ret} {abi_fn}({params}) {{"));
    parts.push(format!("    {fn_typedef} fn = tb_{problem}_resolved_fn;"));
    parts.push("    if (!fn) {".into());
    parts.push(format!("        fn = tb_{problem}_select_impl();"));
    parts.push(format!("        tb_{problem}_resolved_fn = fn;"));
    parts.push("    }".into());
    if ret == "void" {
        parts.push(format!("    fn({call_args});"));
    } else {
        parts.push(format!("    return fn({call_args});"));
    }
    parts.push("}".into());
    parts.push(String::new());
    parts.push("#endif /* TOKBENCH_IMPLEMENTATION */".into());
    parts.push(format!("#endif /* {guard} */"));
    parts.push(String::new());

    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolchain::{TempWorkDir, find_c_compiler, run_cc};

    #[test]
    fn smoke_header_dual_copy_compiles_cleanly_with_real_cc() {
        let Ok(cc) = find_c_compiler() else {
            return;
        };
        let tmp = TempWorkDir::new("tb_amalg_unit").unwrap();
        fs::create_dir_all(tmp.path().join("core")).unwrap();
        fs::write(
            tmp.path().join("core/tokbench_abi.h"),
            abi::tests::SAMPLE_ABI_H,
        )
        .unwrap();
        let pdir = tmp.path().join("problems/utf8_validate");
        fs::create_dir_all(pdir.join("kernels/systems")).unwrap();
        fs::write(
            pdir.join("spec.json"),
            r#"{"id":"utf8_validate","abi_function":"pb_utf8_validate"}"#,
        )
        .unwrap();
        fs::write(
            pdir.join("kernels/baseline.c"),
            "#include \"tokbench_abi.h\"\nint pb_utf8_validate(const uint8_t *src, size_t len) { return src != 0 || len == 0; }\n",
        )
        .unwrap();

        let tricky_kernel = r#"// tokbench-meta: target=generic arch=any requires=none tier=systems model=test author=@ci
#include "tokbench_abi.h"

#define fast_mask(v) ((v) & TBL_MASK[(v) & 3u])
#define is_ok(x) ((x) != 0)

enum CheckKind { CK_FAST = 1, CK_SLOW = 2 };
typedef struct CheckCtx { enum CheckKind kind; size_t n; } check_ctx_t;

static const uint8_t __attribute__((aligned(64))) TBL_MASK[4] = { 0x7Fu, 0x7Fu, 0x7Fu, 0x7Fu };

static __attribute__((noinline)) int check_impl(const check_ctx_t *ctx, const uint8_t *s);
static __attribute__((noinline)) int check_impl(const check_ctx_t *ctx, const uint8_t *s) {
    if (ctx->kind == CK_FAST && ctx->n > 0) {
        return is_ok(fast_mask(s[0]) <= 0x7Fu);
    }
    return 1;
}

PB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len) {
    check_ctx_t c = { .kind = CK_FAST, .n = len };
    return check_impl(&c, src);
}
"#;
        let kpath = pdir.join("kernels/systems/generic__tricky.c");
        fs::write(&kpath, tricky_kernel).unwrap();

        let repo = KernelsRepo::discover(Some(tmp.path())).unwrap();
        let meta = parse_or_infer_meta(&kpath, tricky_kernel, KernelTier::Systems);
        let hdr =
            render_verify_smoke_header(&repo, "utf8_validate", &kpath, &meta, tricky_kernel)
                .unwrap();

        let hdr_path = tmp.path().join("tokbench_utf8_validate.h");
        let shim_path = tmp.path().join("smoke.c");
        let obj_path = tmp.path().join("smoke.o");
        fs::write(&hdr_path, &hdr).unwrap();
        fs::write(
            &shim_path,
            "#define TOKBENCH_IMPLEMENTATION\n#include \"tokbench_utf8_validate.h\"\n",
        )
        .unwrap();

        let mut args = vec![
            "-std=c11".into(),
            "-O2".into(),
            "-c".into(),
            format!("-I{}", tmp.path().display()),
            shim_path.display().to_string(),
            "-o".into(),
            obj_path.display().to_string(),
        ];
        if cfg!(target_os = "windows") {
            args.insert(2, "-D_CRT_SECURE_NO_WARNINGS".into());
        }
        let out = run_cc(&cc, &args).unwrap();
        assert!(
            out.status.success(),
            "dual-copy smoke header failed to compile:\n{}\n--- HEADER ---\n{}",
            String::from_utf8_lossy(&out.stderr),
            hdr
        );
    }

    #[test]
    fn arm64_arch_guard_covers_optional_extensions_and_fails_closed() {
        let (g_sha3, _, _) = arch_guard_for("arm64", &["neon".into(), "sha3".into()]);
        assert_eq!(
            g_sha3,
            "#if (defined(__aarch64__) || defined(_M_ARM64)) && defined(__ARM_NEON) && defined(__ARM_FEATURE_SHA3)"
        );

        let (g_multi, _, _) = arch_guard_for(
            "arm64",
            &[
                "neon".into(),
                "dotprod".into(),
                "fp16".into(),
                "crc32".into(),
                "lse".into(),
                "rcpc".into(),
                "bf16".into(),
                "i8mm".into(),
                "sme".into(),
            ],
        );
        assert!(g_multi.contains("defined(__ARM_FEATURE_DOTPROD)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_FP16_VECTOR_ARITHMETIC)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_CRC32)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_ATOMICS)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_RCPC)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_BF16_VECTOR_ARITHMETIC)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_MATMUL_INT8)"));
        assert!(g_multi.contains("defined(__ARM_FEATURE_SME)"));

        let (g_unknown, _, _) = arch_guard_for("arm64", &["neon".into(), "future_ext99".into()]);
        assert!(g_unknown.ends_with("&& 0"), "expected fail-closed guard, got: {g_unknown}");
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn arm64_sha3_smoke_header_compiles_portably_without_sha3() {
        let Ok(cc) = find_c_compiler() else {
            return;
        };
        let tmp = TempWorkDir::new("tb_amalg_sha3").unwrap();
        fs::create_dir_all(tmp.path().join("core")).unwrap();
        fs::write(
            tmp.path().join("core/tokbench_abi.h"),
            abi::tests::SAMPLE_ABI_H,
        )
        .unwrap();
        let pdir = tmp.path().join("problems/utf8_validate");
        fs::create_dir_all(pdir.join("kernels/systems")).unwrap();
        fs::write(
            pdir.join("spec.json"),
            r#"{"id":"utf8_validate","abi_function":"pb_utf8_validate"}"#,
        )
        .unwrap();
        fs::write(
            pdir.join("kernels/baseline.c"),
            "#include \"tokbench_abi.h\"\nint pb_utf8_validate(const uint8_t *src, size_t len) { return src != 0 || len == 0; }\n",
        )
        .unwrap();

        let sha3_kernel = r#"// tokbench-meta: target=sku:test arch=arm64 requires=neon,sha3 tier=systems model=test
#include "tokbench_abi.h"
#include <arm_neon.h>

static inline uint8x16_t mix_bcax(uint8x16_t a, uint8x16_t b) {
    return vbcaxq_u8(a, b, vdupq_n_u8(0x7F));
}

PB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len) {
    if (len < 16) return src != 0 || len == 0;
    uint8x16_t v = mix_bcax(vld1q_u8(src), vdupq_n_u8(0x80));
    return vmaxvq_u8(v) <= 0xFF;
}
"#;
        let kpath = pdir.join("kernels/systems/test__sha3.c");
        fs::write(&kpath, sha3_kernel).unwrap();

        let repo = KernelsRepo::discover(Some(tmp.path())).unwrap();
        let meta = parse_or_infer_meta(&kpath, sha3_kernel, KernelTier::Systems);
        let hdr =
            render_verify_smoke_header(&repo, "utf8_validate", &kpath, &meta, sha3_kernel).unwrap();
        assert!(hdr.contains("defined(__ARM_FEATURE_SHA3)"));

        let hdr_path = tmp.path().join("tokbench_utf8_validate.h");
        let shim_path = tmp.path().join("smoke_sha3.c");
        fs::write(&hdr_path, &hdr).unwrap();
        fs::write(
            &shim_path,
            "#define TOKBENCH_IMPLEMENTATION\n#include \"tokbench_utf8_validate.h\"\n",
        )
        .unwrap();

        // 1. Baseline portable ARMv8.0-A compile (NO +sha3): must compile cleanly and fall back.
        let obj_portable = tmp.path().join("smoke_v8a.o");
        let mut portable_args = vec![
            "-std=c11".into(),
            "-O2".into(),
            "-march=armv8-a".into(),
            "-c".into(),
            format!("-I{}", tmp.path().display()),
            shim_path.display().to_string(),
            "-o".into(),
            obj_portable.display().to_string(),
        ];
        if cfg!(target_os = "windows") {
            portable_args.insert(2, "-D_CRT_SECURE_NO_WARNINGS".into());
        }
        let out_p = run_cc(&cc, &portable_args).unwrap();
        assert!(
            out_p.status.success(),
            "portable armv8-a compile failed for arm64 sha3 amalgamated header:\n{}",
            String::from_utf8_lossy(&out_p.stderr)
        );

        // 2. SHA3-enabled compile: both duplicated copies must compile cleanly without collisions.
        let obj_sha3 = tmp.path().join("smoke_sha3.o");
        let mut sha3_args = vec![
            "-std=c11".into(),
            "-O2".into(),
            "-march=armv8.2-a+sha3".into(),
            "-c".into(),
            format!("-I{}", tmp.path().display()),
            shim_path.display().to_string(),
            "-o".into(),
            obj_sha3.display().to_string(),
        ];
        if cfg!(target_os = "windows") {
            sha3_args.insert(2, "-D_CRT_SECURE_NO_WARNINGS".into());
        }
        let out_s = run_cc(&cc, &sha3_args).unwrap();
        assert!(
            out_s.status.success(),
            "armv8.2-a+sha3 compile failed for arm64 sha3 amalgamated header:\n{}",
            String::from_utf8_lossy(&out_s.stderr)
        );
    }
}
