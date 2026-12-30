use super::ablation_templates::build_scaffold;
use super::verifier::audit_c_object_symbols_with_includes;
use super::{
    DEFAULT_RACE_TIMEOUT_SECS, DEFAULT_VERIFY_SAN_TIMEOUT_SECS, TempWorkDir, TimedRunResult,
    c_isa_flags, exe_suffix, find_c_compiler, native_cpu_flag, resolve_timeout, run_cc,
    run_command_with_timeout, shared_lib_ext,
};
use crate::error::{CliError, CliResult};
use crate::hardware::{HardwareProfile, normalize_arch, normalize_isa_feature};
use crate::kernel::audit;
use crate::kernel::repo::KernelsRepo;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const META_PREFIX: &str = "// tokbench-ablation-meta:";

#[derive(Debug, Clone, Serialize)]
pub struct AblationVariantMeta {
    pub variant: String,
    pub file: String,
    pub arch: String,
    pub requires: Vec<String>,
    pub hypothesis: String,
    pub explicit_header: bool,
    pub compatible_with_host: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AblationSummary {
    pub problem: String,
    pub ablation: String,
    pub path: String,
    pub abi_function: String,
    pub question: String,
    pub regimes: Vec<String>,
    pub variants: Vec<AblationVariantMeta>,
    pub recorded_skus: Vec<String>,
    pub host_sku_recorded: bool,
}

#[derive(Debug, Serialize)]
pub struct AblationListOutput {
    pub host_arch: String,
    pub host_sku: String,
    pub ablations: Vec<AblationSummary>,
}

#[derive(Debug, Serialize)]
pub struct AblationShowOutput {
    pub host_arch: String,
    pub host_sku: String,
    pub problem: String,
    pub ablation: String,
    pub path: String,
    pub readme_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    pub spec: Value,
    pub variants: Vec<AblationVariantMeta>,
    pub host_sku_recorded: bool,
}

pub struct InitAblationRequest<'a> {
    pub problem: &'a str,
    pub ablation: &'a str,
    pub question: Option<&'a str>,
    pub force: bool,
}

#[derive(Debug, Serialize)]
pub struct AblationInitOutput {
    pub created_dir: String,
    pub problem: String,
    pub ablation: String,
    pub files: Vec<String>,
    pub next_steps: Vec<String>,
}

pub struct NewAblationVariantRequest<'a> {
    pub problem: &'a str,
    pub ablation: &'a str,
    pub variant: &'a str,
    pub arch: Option<&'a str>,
    pub requires: Option<&'a str>,
    pub hypothesis: Option<&'a str>,
    pub from: Option<&'a str>,
    pub force: bool,
}

#[derive(Debug, Serialize)]
pub struct AblationNewOutput {
    pub created: String,
    pub problem: String,
    pub ablation: String,
    pub meta_line: String,
    pub meta: AblationVariantMeta,
    pub seeded_from: String,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AblationVariantVerifyResult {
    pub variant: String,
    pub file: String,
    pub ok: bool,
    pub skipped: bool,
    pub stage: String,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AblationVerifyOutput {
    pub ok: bool,
    pub problem: String,
    pub ablation: String,
    pub host_arch: String,
    pub host_sku: String,
    pub total: usize,
    pub passed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub results: Vec<AblationVariantVerifyResult>,
}

#[derive(Debug, Serialize)]
pub struct AblationRunOutput {
    pub ok: bool,
    pub problem: String,
    pub ablation: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub os: String,
    pub arch: String,
    pub recorded_to_spec: bool,
    pub skipped_variants: Vec<String>,
    pub result: Value,
}

fn is_valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Parses `key=value` and `key="quoted value"` pairs from line 1 `// tokbench-ablation-meta:`.
fn parse_kv_pairs(rest: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let bytes = rest.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let k_start = i;
        while i < n && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = rest[k_start..i].trim().to_ascii_lowercase();
        if i >= n || bytes[i] != b'=' {
            while i < n && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1; // skip '='
        let val = if i < n && bytes[i] == b'"' {
            i += 1;
            let mut s = String::new();
            while i < n && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < n {
                    s.push(bytes[i + 1] as char);
                    i += 2;
                } else {
                    s.push(bytes[i] as char);
                    i += 1;
                }
            }
            if i < n && bytes[i] == b'"' {
                i += 1;
            }
            s
        } else {
            let v_start = i;
            while i < n && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            rest[v_start..i].to_string()
        };
        if !key.is_empty() {
            pairs.push((key, val));
        }
    }
    pairs
}

pub fn parse_variant_meta(path: &Path, src: &str, hw: &HardwareProfile) -> AblationVariantMeta {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown.c")
        .to_string();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let default_variant = stem.split_once("__").map(|(_, v)| v).unwrap_or(&stem).to_string();

    let first_line = src.lines().next().unwrap_or("").trim();
    let mut arch = "any".to_string();
    let mut requires: Vec<String> = Vec::new();
    let mut variant = default_variant;
    let mut hypothesis = String::new();
    let mut explicit_header = false;

    if let Some(rest) = first_line.strip_prefix(META_PREFIX) {
        explicit_header = true;
        for (k, v) in parse_kv_pairs(rest) {
            match k.as_str() {
                "arch" => arch = normalize_arch(&v),
                "requires" => {
                    requires = v
                        .split(',')
                        .map(normalize_isa_feature)
                        .filter(|f| !f.is_empty() && f != "none")
                        .collect();
                    requires.sort();
                    requires.dedup();
                }
                "variant" => {
                    if !v.trim().is_empty() {
                        variant = v.trim().to_string();
                    }
                }
                "hypothesis" => hypothesis = v,
                _ => {}
            }
        }
    }

    let compatible_with_host = hw.supports_arch(&arch) && hw.supports_all_requires(&requires);
    AblationVariantMeta {
        variant,
        file: fname,
        arch,
        requires,
        hypothesis,
        explicit_header,
        compatible_with_host,
    }
}

fn format_meta_line(arch: &str, requires: &[String], variant: &str, hypothesis: &str) -> String {
    let req = if requires.is_empty() {
        "none".to_string()
    } else {
        requires.join(",")
    };
    let escaped = hypothesis.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{META_PREFIX} arch={arch} requires={req} variant={variant} hypothesis=\"{escaped}\"")
}

fn replace_or_prepend_ablation_header(src: &str, meta_line: &str) -> String {
    let mut lines = src.lines();
    match lines.next() {
        Some(first) if first.trim_start().starts_with(META_PREFIX) => {
            let rest: Vec<&str> = lines.collect();
            if rest.is_empty() {
                format!("{meta_line}\n")
            } else {
                format!("{meta_line}\n{}\n", rest.join("\n"))
            }
        }
        _ => format!("{meta_line}\n{src}"),
    }
}

fn load_spec_json(ablation_dir: &Path) -> CliResult<Value> {
    let p = ablation_dir.join("spec.json");
    let raw = fs::read_to_string(&p)
        .map_err(|e| CliError::new(format!("read {}: {e}", p.display())))?;
    serde_json::from_str::<Value>(&raw)
        .map_err(|e| CliError::new(format!("parse {}: {e}", p.display())))
}

/// Discovers all variant `.c` files under `variants/`, placing `generic__scalar.c` (or `scalar`) first
/// so `ratio_vs_first` in `harness.c` stays anchored to the portable baseline.
fn discover_variants(
    ablation_dir: &Path,
    hw: &HardwareProfile,
) -> CliResult<Vec<(PathBuf, AblationVariantMeta)>> {
    let vdir = ablation_dir.join("variants");
    let mut paths: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(&vdir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("c") {
                paths.push(p);
            }
        }
    }
    paths.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let a_anchor = usize::from(!(an == "generic__scalar.c" || an == "generic__baseline.c"));
        let b_anchor = usize::from(!(bn == "generic__scalar.c" || bn == "generic__baseline.c"));
        (a_anchor, an).cmp(&(b_anchor, bn))
    });

    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let src = fs::read_to_string(&p)
            .map_err(|e| CliError::new(format!("read {}: {e}", p.display())))?;
        let meta = parse_variant_meta(&p, &src, hw);
        out.push((p, meta));
    }
    Ok(out)
}

fn parse_only_filter(only: Option<&str>) -> Option<HashSet<String>> {
    only.map(|csv| {
        csv.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    })
}

fn matches_only(path: &Path, meta: &AblationVariantMeta, only: &Option<HashSet<String>>) -> bool {
    let Some(set) = only else {
        return true;
    };
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    set.contains(&meta.variant) || set.contains(stem) || set.contains(&meta.file)
}

fn extract_recorded_skus(spec: &Value) -> Vec<String> {
    spec.get("recorded_runs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("sku_id").and_then(|s| s.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn build_summary(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    ablation: &str,
    ablation_dir: &Path,
) -> CliResult<AblationSummary> {
    let spec = load_spec_json(ablation_dir)?;
    let variants: Vec<AblationVariantMeta> = discover_variants(ablation_dir, hw)?
        .into_iter()
        .map(|(_, m)| m)
        .collect();
    let recorded_skus = extract_recorded_skus(&spec);
    let host_sku_recorded = recorded_skus.iter().any(|s| s == &hw.sku_id);
    let regimes = spec
        .get("regimes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("name").and_then(|s| s.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();

    Ok(AblationSummary {
        problem: problem.to_string(),
        ablation: ablation.to_string(),
        path: repo.relative_slash(ablation_dir),
        abi_function: spec
            .get("abi_function")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        question: spec
            .get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        regimes,
        variants,
        recorded_skus,
        host_sku_recorded,
    })
}

/* ---- 1. `tokbench ablation list` ---- */

pub fn run_list(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem_opt: Option<&str>,
) -> CliResult<AblationListOutput> {
    let probs = match problem_opt {
        Some(p) => {
            repo.problem_dir(p)?;
            vec![p.to_string()]
        }
        None => repo.list_problems(),
    };
    let mut ablations = Vec::new();
    for p in probs {
        for name in repo.list_ablations(&p)? {
            let dir = repo.ablation_dir(&p, &name)?;
            ablations.push(build_summary(repo, hw, &p, &name, &dir)?);
        }
    }
    Ok(AblationListOutput {
        host_arch: hw.arch.clone(),
        host_sku: hw.sku_id.clone(),
        ablations,
    })
}

/* ---- 2. `tokbench ablation show` ---- */

pub fn run_show(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    ablation: &str,
) -> CliResult<AblationShowOutput> {
    let dir = repo.ablation_dir(problem, ablation)?;
    let spec = load_spec_json(&dir)?;
    let variants: Vec<AblationVariantMeta> = discover_variants(&dir, hw)?
        .into_iter()
        .map(|(_, m)| m)
        .collect();
    let recorded_skus = extract_recorded_skus(&spec);
    let host_sku_recorded = recorded_skus.iter().any(|s| s == &hw.sku_id);
    let readme = dir.join("README.md");
    let readme_path = readme.is_file().then(|| repo.relative_slash(&readme));
    let readme_body = readme.is_file().then(|| {
        const MAX_README_BYTES: usize = 16_384;
        fs::read_to_string(&readme).ok().map(|text| {
            if text.len() <= MAX_README_BYTES {
                text
            } else {
                let mut end = MAX_README_BYTES;
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}\n\n... (truncated; read full `{}`)", &text[..end], readme.display())
            }
        })
    }).flatten();

    Ok(AblationShowOutput {
        host_arch: hw.arch.clone(),
        host_sku: hw.sku_id.clone(),
        problem: problem.to_string(),
        ablation: ablation.to_string(),
        path: repo.relative_slash(&dir),
        readme_path,
        readme: readme_body,
        spec,
        variants,
        host_sku_recorded,
    })
}

/* ---- 2b. `tokbench ablation init` ---- */

pub fn run_init(repo: &KernelsRepo, req: InitAblationRequest<'_>) -> CliResult<AblationInitOutput> {
    if !is_valid_slug(req.ablation) {
        return Err(CliError::new(format!(
            "invalid ablation slug `{}` (expected lowercase alphanumeric + underscores, e.g. `skewed_search`)",
            req.ablation
        )));
    }
    repo.problem_dir(req.problem)?;
    let scaffold = build_scaffold(req.problem, req.ablation)?;
    let dir = repo.ablations_dir(req.problem)?.join(req.ablation);
    let vdir = dir.join("variants");

    let spec_path = dir.join("spec.json");
    let readme_path = dir.join("README.md");
    let harness_path = dir.join("harness.c");
    let scalar_path = vdir.join("generic__scalar.c");

    if !req.force && (spec_path.exists() || harness_path.exists() || scalar_path.exists()) {
        return Err(CliError::new(format!(
            "ablation `{}/{}` already exists at `{}` (pass `--force` to overwrite)",
            req.problem,
            req.ablation,
            repo.relative_slash(&dir)
        )));
    }

    fs::create_dir_all(&vdir)
        .map_err(|e| CliError::new(format!("mkdir {}: {e}", vdir.display())))?;

    let question = req
        .question
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(scaffold.default_question);

    let spec_val = serde_json::json!({
        "ablation_id": req.ablation,
        "problem": req.problem,
        "version": "1.0",
        "gating": false,
        "abi_function": scaffold.abi_function,
        "abi_signature": scaffold.abi_signature,
        "question": question,
        "regimes": scaffold.regimes_json,
        "variant_notes": {
            "scalar": {
                "status": "baseline",
                "takeaway": "Portable C11 scalar reference baseline"
            }
        },
        "guidance": [],
        "recorded_runs": []
    });
    let spec_str = serde_json::to_string_pretty(&spec_val)
        .map_err(|e| CliError::new(format!("serialize spec.json: {e}")))?;

    let readme_str = format!(
        "# Ablation: `{} / {}`\n\n\
         > **Non-gating research ablation.** Results here measure isolated paradigms for guidance across CPUs and follow-up agents. They do **not** guarantee linear composition into a full kernel; canonical leaderboard promotion always uses `tokbench race`.\n\n\
         ## Controlled Question\n\n\
         {question}\n\n\
         ## Run on Your CPU\n\n\
         ```bash\n\
         tokbench ablation show {} {}\n\
         tokbench ablation verify {} {} --skip-incompatible-arch\n\
         tokbench ablation run {} {} --record\n\
         tokbench ablation new {} {} my_variant --from scalar --hypothesis \"...\"\n\
         ```\n\n\
         ## Notes & Bottleneck Guidance\n\n\
         - Multi-SKU measured runs are stored canonically in `spec.json` (`recorded_runs`).\n\
         - Record why rejected variants lost in `spec.json` (`variant_notes` / `guidance`) and summarize key takeaways here.\n",
        req.problem, req.ablation,
        req.problem, req.ablation,
        req.problem, req.ablation,
        req.problem, req.ablation,
        req.problem, req.ablation,
    );

    fs::write(&spec_path, format!("{spec_str}\n"))
        .map_err(|e| CliError::new(format!("write {}: {e}", spec_path.display())))?;
    fs::write(&readme_path, &readme_str)
        .map_err(|e| CliError::new(format!("write {}: {e}", readme_path.display())))?;
    fs::write(&harness_path, &scaffold.harness_c)
        .map_err(|e| CliError::new(format!("write {}: {e}", harness_path.display())))?;
    fs::write(&scalar_path, &scaffold.scalar_c)
        .map_err(|e| CliError::new(format!("write {}: {e}", scalar_path.display())))?;

    let files = vec![
        repo.relative_slash(&spec_path),
        repo.relative_slash(&readme_path),
        repo.relative_slash(&harness_path),
        repo.relative_slash(&scalar_path),
    ];
    let next_steps = vec![
        format!(
            "Customize controlled regimes/corners in `{}` and `{}` if needed",
            repo.relative_slash(&harness_path),
            repo.relative_slash(&spec_path)
        ),
        format!("tokbench ablation verify {} {}", req.problem, req.ablation),
        format!(
            "tokbench ablation new {} {} <variant_slug> --from scalar --hypothesis \"...\"",
            req.problem, req.ablation
        ),
        format!("tokbench ablation run {} {} --record", req.problem, req.ablation),
    ];

    Ok(AblationInitOutput {
        created_dir: repo.relative_slash(&dir),
        problem: req.problem.to_string(),
        ablation: req.ablation.to_string(),
        files,
        next_steps,
    })
}

/* ---- 3. `tokbench ablation new` ---- */

fn default_ablation_requires(hw: &HardwareProfile, arch: &str) -> Vec<String> {
    if arch == "any" {
        return Vec::new();
    }
    if arch == "arm64" && hw.has_feature("neon") {
        return vec!["neon".into()];
    }
    if arch == "x86_64" && hw.has_feature("avx2") {
        return vec!["avx2".into()];
    }
    Vec::new()
}

pub fn run_new(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    req: NewAblationVariantRequest<'_>,
) -> CliResult<AblationNewOutput> {
    if !is_valid_slug(req.variant) {
        return Err(CliError::new(format!(
            "invalid variant slug `{}` (expected lowercase alphanumeric + underscores, e.g. `4u16_prefetch`)",
            req.variant
        )));
    }
    let dir = repo.ablation_dir(req.problem, req.ablation)?;
    let spec = load_spec_json(&dir)?;
    let vdir = dir.join("variants");
    fs::create_dir_all(&vdir)
        .map_err(|e| CliError::new(format!("mkdir {}: {e}", vdir.display())))?;

    let arch = match req.arch {
        Some(a) => normalize_arch(a),
        None => hw.arch.clone(),
    };
    let requires: Vec<String> = match req.requires {
        Some(csv) => {
            let mut v: Vec<String> = csv
                .split(',')
                .map(normalize_isa_feature)
                .filter(|f| !f.is_empty() && f != "none")
                .collect();
            v.sort();
            v.dedup();
            v
        }
        None => default_ablation_requires(hw, &arch),
    };
    let hypothesis = req
        .hypothesis
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Describe the single variable or paradigm this variant tests");

    let prefix = if arch == "any" { "generic" } else { arch.as_str() };
    let fname = format!("{prefix}__{}.c", req.variant);
    let out_path = vdir.join(&fname);
    if out_path.exists() && !req.force {
        return Err(CliError::new(format!(
            "ablation variant `{}` already exists (pass `--force` to overwrite or pick another variant slug)",
            out_path.display()
        )));
    }

    let meta_line = format_meta_line(&arch, &requires, req.variant, hypothesis);

    let (content, seeded_from) = match req.from {
        Some(seed) => {
            let existing = discover_variants(&dir, hw)?;
            let matched = existing.iter().find(|(p, m)| {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                m.variant == seed || stem == seed || m.file == seed
            });
            let src_path = if let Some((p, _)) = matched {
                p.clone()
            } else {
                repo.resolve_input_path(Path::new(seed))
            };
            let raw = fs::read_to_string(&src_path).map_err(|e| {
                CliError::new(format!("read seed `{}`: {e}", src_path.display()))
            })?;
            (
                replace_or_prepend_ablation_header(&raw, &meta_line),
                repo.relative_slash(&src_path),
            )
        }
        None => {
            let sig = spec
                .get("abi_signature")
                .and_then(|v| v.as_str())
                .unwrap_or("size_t pb_u32_ablation(const uint32_t *a, size_t n, const uint32_t *b, size_t m, uint32_t *out)");
            let inc = if dir.join("ablation_common.h").is_file() {
                "#include \"ablation_common.h\""
            } else {
                "#include \"tokbench_abi.h\""
            };
            let body = format!(
                "{meta_line}\n{inc}\n\nPB_EXPORT {sig} {{\n    /* TODO: implement pure stateless C11 ablation variant */\n    (void)a; (void)n; (void)b; (void)m; (void)out;\n    return 0;\n}}\n"
            );
            (body, "ablation_stub".to_string())
        }
    };

    fs::write(&out_path, &content)
        .map_err(|e| CliError::new(format!("write {}: {e}", out_path.display())))?;
    let meta = parse_variant_meta(&out_path, &content, hw);
    let rel = repo.relative_slash(&out_path);

    let next_steps = vec![
        format!("Edit `{rel}` while keeping line 1 `// tokbench-ablation-meta:` intact"),
        format!(
            "tokbench ablation verify {} {} --only {}",
            req.problem, req.ablation, req.variant
        ),
        format!("tokbench ablation run {} {}", req.problem, req.ablation),
    ];

    Ok(AblationNewOutput {
        created: rel,
        problem: req.problem.to_string(),
        ablation: req.ablation.to_string(),
        meta_line,
        meta,
        seeded_from,
        next_steps,
    })
}

/* ---- 4. `tokbench ablation verify` ---- */

fn compile_harness(
    cc: &str,
    repo: &KernelsRepo,
    ablation_dir: &Path,
    out_bin: &Path,
    sanitize: bool,
) -> CliResult<()> {
    let mut args = vec!["-std=c11".into(), native_cpu_flag().into()];
    if sanitize {
        args.extend(["-O1".into(), "-g".into()]);
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        } else {
            args.extend([
                "-fsanitize=address,undefined".into(),
                "-fno-sanitize-recover=all".into(),
                "-fno-omit-frame-pointer".into(),
            ]);
        }
    } else {
        args.push("-O3".into());
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        }
    }
    args.extend([
        format!("-I{}", repo.core_dir().display()),
        format!("-I{}", repo.root().display()),
        ablation_dir.join("harness.c").display().to_string(),
    ]);
    if !cfg!(target_os = "windows") {
        args.extend(["-lm".into(), "-ldl".into()]);
    }
    args.extend(["-o".into(), out_bin.display().to_string()]);

    let out = run_cc(cc, &args)?;
    if !out.status.success() {
        return Err(CliError::new(format!(
            "failed to compile ablation harness:\n{}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn compile_variant_lib(
    cc: &str,
    repo: &KernelsRepo,
    ablation_dir: &Path,
    hw: &HardwareProfile,
    variant_path: &Path,
    meta: &AblationVariantMeta,
    out_lib: &Path,
    sanitize: bool,
) -> Result<(), String> {
    let mut args = vec!["-std=c11".into(), "-shared".into(), native_cpu_flag().into()];
    if sanitize {
        args.extend(["-O1".into(), "-g".into()]);
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        } else {
            args.extend([
                "-fPIC".into(),
                "-fsanitize=address,undefined".into(),
                "-fno-sanitize-recover=all".into(),
                "-fno-omit-frame-pointer".into(),
            ]);
        }
    } else {
        args.push("-O3".into());
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        } else {
            args.push("-fPIC".into());
        }
    }
    args.extend(c_isa_flags(&meta.arch, &meta.requires, &hw.os));
    args.extend([
        format!("-I{}", repo.core_dir().display()),
        format!("-I{}", ablation_dir.display()),
        variant_path.display().to_string(),
    ]);
    if !cfg!(target_os = "windows") {
        args.push("-lm".into());
    }
    args.extend(["-o".into(), out_lib.display().to_string()]);

    let out = run_cc(cc, &args).map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

fn static_and_meta_audit(
    path: &Path,
    src: &str,
    meta: &AblationVariantMeta,
    hw: &HardwareProfile,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut meta_errs = Vec::new();
    let mut warnings = Vec::new();
    if !meta.explicit_header {
        meta_errs.push("Missing line-1 `// tokbench-ablation-meta:` header".into());
    }
    if !is_valid_slug(&meta.variant) {
        meta_errs.push(format!("Invalid variant slug `{}`", meta.variant));
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if !is_valid_slug(stem) {
        meta_errs.push(format!(
            "Invalid variant filename `{}` (expected lowercase alphanumeric + underscores)",
            meta.file
        ));
    }
    if meta.hypothesis.trim().is_empty() {
        warnings.push("Missing `hypothesis=\"...\"` description in `// tokbench-ablation-meta:`".into());
    }

    let mut incompat = Vec::new();
    if !hw.supports_arch(&meta.arch) {
        incompat.push(format!(
            "Variant targets `arch={}`, incompatible with host `arch={}`",
            meta.arch, hw.arch
        ));
    }
    if !hw.supports_all_requires(&meta.requires) {
        let missing: Vec<String> = meta
            .requires
            .iter()
            .filter(|r| !hw.has_feature(r))
            .cloned()
            .collect();
        incompat.push(format!(
            "Variant requires unsupported host ISA features: {}",
            missing.join(",")
        ));
    }

    let audit_errs = audit::audit_c(src);
    meta_errs.extend(audit_errs);
    (meta_errs, incompat, warnings)
}

pub fn run_verify(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    ablation: &str,
    only_opt: Option<&str>,
    skip_incompatible_arch: bool,
    timeout_secs: Option<u64>,
) -> CliResult<AblationVerifyOutput> {
    let dir = repo.ablation_dir(problem, ablation)?;
    let only = parse_only_filter(only_opt);
    let all_vars = discover_variants(&dir, hw)?;
    let selected: Vec<(PathBuf, AblationVariantMeta)> = all_vars
        .into_iter()
        .filter(|(p, m)| matches_only(p, m, &only))
        .collect();
    if selected.is_empty() {
        return Err(CliError::new(format!(
            "no ablation variants matched under `{}`",
            repo.relative_slash(&dir.join("variants"))
        )));
    }

    let cc = find_c_compiler()?;
    let tmp = TempWorkDir::new("tb_abl_verify")?;
    let core_dir = repo.core_dir();
    let harness_bin = tmp.path().join(format!("harness_san{}", exe_suffix()));
    let mut harness_built = false;

    let timeout = resolve_timeout(timeout_secs, DEFAULT_VERIFY_SAN_TIMEOUT_SECS);
    let mut results = Vec::with_capacity(selected.len());
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for (vpath, meta) in &selected {
        let src = fs::read_to_string(vpath)
            .map_err(|e| CliError::new(format!("read {}: {e}", vpath.display())))?;
        let (mut errs, incompat, mut warnings) = static_and_meta_audit(vpath, &src, meta, hw);

        if !errs.is_empty() {
            failed += 1;
            results.push(AblationVariantVerifyResult {
                variant: meta.variant.clone(),
                file: meta.file.clone(),
                ok: false,
                skipped: false,
                stage: "static_audit".into(),
                warnings,
                errors: errs,
            });
            continue;
        }
        if !incompat.is_empty() {
            if skip_incompatible_arch {
                skipped += 1;
                warnings.extend(incompat);
                results.push(AblationVariantVerifyResult {
                    variant: meta.variant.clone(),
                    file: meta.file.clone(),
                    ok: true,
                    skipped: true,
                    stage: "skipped_incompatible_arch".into(),
                    warnings,
                    errors: Vec::new(),
                });
            } else {
                failed += 1;
                results.push(AblationVariantVerifyResult {
                    variant: meta.variant.clone(),
                    file: meta.file.clone(),
                    ok: false,
                    skipped: false,
                    stage: "arch_check".into(),
                    warnings,
                    errors: incompat,
                });
            }
            continue;
        }

        let isa = c_isa_flags(&meta.arch, &meta.requires, &hw.os);
        if let Some(sym_errs) =
            audit_c_object_symbols_with_includes(&cc, &[core_dir.as_path(), dir.as_path()], vpath, &isa, &tmp)?
        {
            failed += 1;
            results.push(AblationVariantVerifyResult {
                variant: meta.variant.clone(),
                file: meta.file.clone(),
                ok: false,
                skipped: false,
                stage: "symbol_audit".into(),
                warnings,
                errors: sym_errs,
            });
            continue;
        }

        if !harness_built {
            compile_harness(&cc, repo, &dir, &harness_bin, true)?;
            harness_built = true;
        }

        let lib_path = tmp
            .path()
            .join(format!("{}_san.{}", meta.variant, shared_lib_ext()));
        if let Err(cerr) = compile_variant_lib(&cc, repo, &dir, hw, vpath, meta, &lib_path, true) {
            failed += 1;
            results.push(AblationVariantVerifyResult {
                variant: meta.variant.clone(),
                file: meta.file.clone(),
                ok: false,
                skipped: false,
                stage: "compile_san".into(),
                warnings,
                errors: vec![cerr],
            });
            continue;
        }

        let mut cmd = Command::new(&harness_bin);
        cmd.arg("--verify-only")
            .arg(format!("{}={}", meta.variant, lib_path.display()));
        match run_command_with_timeout(&mut cmd, timeout)? {
            TimedRunResult::TimedOut { timeout, stdout, stderr } => {
                failed += 1;
                errs.push(format!(
                    "ablation harness timed out after {}s\n{}{}",
                    timeout.as_secs(),
                    String::from_utf8_lossy(&stderr),
                    String::from_utf8_lossy(&stdout)
                ));
                results.push(AblationVariantVerifyResult {
                    variant: meta.variant.clone(),
                    file: meta.file.clone(),
                    ok: false,
                    skipped: false,
                    stage: "timeout_san".into(),
                    warnings,
                    errors: errs,
                });
            }
            TimedRunResult::Completed(o) if !o.status.success() => {
                failed += 1;
                errs.push(
                    format!(
                        "{}{}",
                        String::from_utf8_lossy(&o.stderr),
                        String::from_utf8_lossy(&o.stdout)
                    )
                    .trim()
                    .to_string(),
                );
                results.push(AblationVariantVerifyResult {
                    variant: meta.variant.clone(),
                    file: meta.file.clone(),
                    ok: false,
                    skipped: false,
                    stage: "run_san".into(),
                    warnings,
                    errors: errs,
                });
            }
            TimedRunResult::Completed(_) => {
                passed += 1;
                results.push(AblationVariantVerifyResult {
                    variant: meta.variant.clone(),
                    file: meta.file.clone(),
                    ok: true,
                    skipped: false,
                    stage: "passed".into(),
                    warnings,
                    errors: Vec::new(),
                });
            }
        }
    }

    Ok(AblationVerifyOutput {
        ok: failed == 0,
        problem: problem.to_string(),
        ablation: ablation.to_string(),
        host_arch: hw.arch.clone(),
        host_sku: hw.sku_id.clone(),
        total: results.len(),
        passed,
        skipped,
        failed,
        results,
    })
}

/* ---- 5. `tokbench ablation run` ---- */

fn upsert_recorded_run(ablation_dir: &Path, hw: &HardwareProfile, raw_result: &Value) -> CliResult<()> {
    let spec_path = ablation_dir.join("spec.json");
    let mut spec = load_spec_json(ablation_dir)?;
    let rounds = raw_result.get("rounds").and_then(|v| v.as_u64()).unwrap_or(24);

    let mut regimes_obj = serde_json::Map::new();
    if let Some(regs) = raw_result.get("regimes").and_then(|v| v.as_array()) {
        for r in regs {
            let Some(name) = r.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let mut items = Vec::new();
            if let Some(arr) = r.get("results").and_then(|v| v.as_array()) {
                let anchored_to_scalar = arr
                    .first()
                    .and_then(|v| v.get("variant"))
                    .and_then(|v| v.as_str())
                    .is_some_and(|name| name == "scalar" || name == "baseline");
                let ratio_key = if anchored_to_scalar {
                    "ratio_vs_scalar"
                } else {
                    "ratio_vs_first"
                };
                for row in arr {
                    let mut m = row.as_object().cloned().unwrap_or_default();
                    if let Some(ratio) = m.remove("ratio_vs_first") {
                        m.insert(ratio_key.into(), ratio);
                    }
                    items.push(Value::Object(m));
                }
            }
            regimes_obj.insert(name.to_string(), Value::Array(items));
        }
    }

    let entry = serde_json::json!({
        "sku_id": hw.sku_id,
        "cpu_model": hw.cpu_model,
        "os": hw.os,
        "arch": hw.arch,
        "rounds": rounds,
        "regimes": Value::Object(regimes_obj),
    });

    let root = spec
        .as_object_mut()
        .ok_or_else(|| CliError::new("spec.json root must be a JSON object"))?;
    let runs = root
        .entry("recorded_runs")
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = runs
        .as_array_mut()
        .ok_or_else(|| CliError::new("spec.json `recorded_runs` must be a JSON array"))?;
    if let Some(existing) = arr
        .iter_mut()
        .find(|e| e.get("sku_id").and_then(|s| s.as_str()) == Some(hw.sku_id.as_str()))
    {
        *existing = entry;
    } else {
        arr.push(entry);
    }

    let pretty = serde_json::to_string_pretty(&spec)
        .map_err(|e| CliError::new(format!("serialize spec.json: {e}")))?;
    fs::write(&spec_path, format!("{pretty}\n"))
        .map_err(|e| CliError::new(format!("write {}: {e}", spec_path.display())))?;
    Ok(())
}

pub fn run_ablation(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    ablation: &str,
    only_opt: Option<&str>,
    record: bool,
    timeout_secs: Option<u64>,
) -> CliResult<AblationRunOutput> {
    if record && only_opt.is_some() {
        return Err(CliError::new(
            "cannot combine `--record` with `--only`: run all host-compatible variants so ratios stay anchored to the baseline and existing SKU entries in `spec.json` are not truncated",
        ));
    }
    let dir = repo.ablation_dir(problem, ablation)?;
    let only = parse_only_filter(only_opt);
    let all_vars = discover_variants(&dir, hw)?;

    let mut compatible = Vec::new();
    let mut skipped_variants = Vec::new();
    for (p, m) in all_vars {
        if !matches_only(&p, &m, &only) {
            continue;
        }
        if !m.compatible_with_host {
            skipped_variants.push(format!("{} (arch={})", m.variant, m.arch));
            continue;
        }
        compatible.push((p, m));
    }

    if compatible.is_empty() {
        return Err(CliError::new(format!(
            "no host-compatible ablation variants selected for `{problem}/{ablation}` (host arch={})",
            hw.arch
        )));
    }

    let cc = find_c_compiler()?;
    let tmp = TempWorkDir::new("tb_abl_run")?;
    let core_dir = repo.core_dir();

    // Enforce V0 static + symbol audit on every variant before executing untrusted code.
    let mut run_args = Vec::with_capacity(compatible.len());
    for (vpath, meta) in &compatible {
        let src = fs::read_to_string(vpath)
            .map_err(|e| CliError::new(format!("read {}: {e}", vpath.display())))?;
        let audit_errs = audit::audit_c(&src);
        if !audit_errs.is_empty() {
            return Err(CliError::new(format!(
                "V0 static audit failed for ablation variant `{}`:\n{}",
                meta.file,
                audit_errs.join("\n")
            )));
        }
        let isa = c_isa_flags(&meta.arch, &meta.requires, &hw.os);
        if let Some(sym_errs) =
            audit_c_object_symbols_with_includes(&cc, &[core_dir.as_path(), dir.as_path()], vpath, &isa, &tmp)?
        {
            return Err(CliError::new(format!(
                "V0 symbol audit failed for ablation variant `{}`:\n{}",
                meta.file,
                sym_errs.join("\n")
            )));
        }
        let lib_path = tmp
            .path()
            .join(format!("{}.{}", meta.variant, shared_lib_ext()));
        compile_variant_lib(&cc, repo, &dir, hw, vpath, meta, &lib_path, false).map_err(|e| {
            CliError::new(format!(
                "compile ablation variant `{}` failed:\n{e}",
                meta.file
            ))
        })?;
        run_args.push(format!("{}={}", meta.variant, lib_path.display()));
    }

    let harness_bin = tmp.path().join(format!("harness{}", exe_suffix()));
    compile_harness(&cc, repo, &dir, &harness_bin, false)?;

    let timeout = resolve_timeout(timeout_secs, DEFAULT_RACE_TIMEOUT_SECS);
    let mut cmd = Command::new(&harness_bin);
    cmd.args(&run_args);
    let out = match run_command_with_timeout(&mut cmd, timeout)? {
        TimedRunResult::Completed(o) => o,
        TimedRunResult::TimedOut { timeout, stdout, stderr } => {
            return Err(CliError::new(format!(
                "ablation harness timed out after {}s\n{}{}",
                timeout.as_secs(),
                String::from_utf8_lossy(&stderr),
                String::from_utf8_lossy(&stdout)
            )));
        }
    };

    let stderr_txt = String::from_utf8_lossy(&out.stderr);
    if !stderr_txt.is_empty() {
        eprint!("{stderr_txt}");
    }
    if !out.status.success() {
        return Err(CliError::new(format!(
            "ablation harness failed:\n{}{}",
            stderr_txt,
            String::from_utf8_lossy(&out.stdout)
        )));
    }

    let stdout_txt = String::from_utf8_lossy(&out.stdout);
    let raw_result: Value = serde_json::from_str(&stdout_txt).map_err(|e| {
        CliError::new(format!(
            "parse ablation harness JSON failed: {e}\nraw:\n{stdout_txt}"
        ))
    })?;

    if record {
        upsert_recorded_run(&dir, hw, &raw_result)?;
    }

    Ok(AblationRunOutput {
        ok: true,
        problem: problem.to_string(),
        ablation: ablation.to_string(),
        cpu_model: hw.cpu_model.clone(),
        sku_id: hw.sku_id.clone(),
        os: hw.os.clone(),
        arch: hw.arch.clone(),
        recorded_to_spec: record,
        skipped_variants,
        result: raw_result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn mock_hw(arch: &str, feats: &[&str]) -> HardwareProfile {
        HardwareProfile {
            os: "macos".into(),
            arch: arch.into(),
            vendor: "apple".into(),
            cpu_model: "Apple M3 Pro".into(),
            cpu_id_raw: "test".into(),
            sku_id: "apple_m3_pro_6p6e_arm64".into(),
            microarch_id: "apple_m3_series".into(),
            isa_family_id: "arm64_neon".into(),
            inheritance_chain: vec!["generic".into()],
            total_cores: 12,
            physical_cores: 12,
            p_cores: 6,
            e_cores: 6,
            cache_line_bytes: 128,
            ram_gb: 36.0,
            caches_kb: BTreeMap::new(),
            isa_features: feats.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn parses_ablation_meta_header_with_quoted_hypothesis() {
        let hw = mock_hw("arm64", &["neon", "dotprod"]);
        let src = "// tokbench-ablation-meta: arch=arm64 requires=neon,dotprod variant=4u16_addp hypothesis=\"Tests 4-stream u16 with vpaddq\"\n#include \"tokbench_abi.h\"\n";
        let m = parse_variant_meta(Path::new("arm64__4u16_addp.c"), src, &hw);
        assert!(m.explicit_header);
        assert_eq!(m.variant, "4u16_addp");
        assert_eq!(m.arch, "arm64");
        assert_eq!(m.requires, vec!["dotprod", "neon"]);
        assert_eq!(m.hypothesis, "Tests 4-stream u16 with vpaddq");
        assert!(m.compatible_with_host);

        let x86_hw = mock_hw("x86_64", &["avx2"]);
        let m2 = parse_variant_meta(Path::new("arm64__4u16_addp.c"), src, &x86_hw);
        assert!(!m2.compatible_with_host);
    }

    #[test]
    fn new_and_list_and_record_upsert_work_on_fixture() {
        let tmp = TempWorkDir::new("tb_abl_unit").unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("core")).unwrap();
        fs::write(root.join("core/tokbench_abi.h"), "// abi\n").unwrap();
        let pdir = root.join("problems/u32_intersect");
        let adir = pdir.join("ablations/balanced_simd");
        fs::create_dir_all(adir.join("variants")).unwrap();
        fs::write(pdir.join("spec.json"), "{}\n").unwrap();
        fs::write(
            adir.join("spec.json"),
            r#"{"ablation_id":"balanced_simd","problem":"u32_intersect","abi_function":"pb_u32_ablation","abi_signature":"size_t pb_u32_ablation(const uint32_t *a, size_t n, const uint32_t *b, size_t m, uint32_t *out)","question":"Test question","regimes":[{"name":"dense"}],"recorded_runs":[]}"#,
        )
        .unwrap();
        fs::write(adir.join("harness.c"), "int main(void){return 0;}\n").unwrap();
        fs::write(
            adir.join("variants/generic__scalar.c"),
            "// tokbench-ablation-meta: arch=any requires=none variant=scalar hypothesis=\"Baseline\"\n#include \"tokbench_abi.h\"\n",
        )
        .unwrap();

        let repo = KernelsRepo::discover(Some(root)).unwrap();
        let hw = mock_hw("arm64", &["neon"]);

        let created = run_new(
            &repo,
            &hw,
            NewAblationVariantRequest {
                problem: "u32_intersect",
                ablation: "balanced_simd",
                variant: "4u16_test",
                arch: None,
                requires: None,
                hypothesis: Some("Test 4-stream"),
                from: Some("scalar"),
                force: false,
            },
        )
        .unwrap();
        assert!(created.created.ends_with("variants/arm64__4u16_test.c"));
        assert_eq!(created.meta.variant, "4u16_test");

        let listed = run_list(&repo, &hw, Some("u32_intersect")).unwrap();
        assert_eq!(listed.ablations.len(), 1);
        assert_eq!(listed.ablations[0].variants.len(), 2);
        assert_eq!(listed.ablations[0].variants[0].variant, "scalar");

        // Record once, then upsert again for the same SKU -> still 1 recorded_runs entry
        let fake_raw = serde_json::json!({
            "rounds": 24,
            "regimes": [{
                "name": "dense",
                "results": [{"variant": "scalar", "p50_us": 500.0, "ratio_vs_first": 1.0}]
            }]
        });
        upsert_recorded_run(&adir, &hw, &fake_raw).unwrap();
        upsert_recorded_run(&adir, &hw, &fake_raw).unwrap();
        let spec = load_spec_json(&adir).unwrap();
        assert_eq!(spec["recorded_runs"].as_array().unwrap().len(), 1);
        assert_eq!(
            spec["recorded_runs"][0]["regimes"]["dense"][0]["ratio_vs_scalar"],
            1.0
        );
    }

    #[test]
    fn static_audit_blocks_unsafe_ablation_variant() {
        let hw = mock_hw("arm64", &["neon"]);
        let bad = "// tokbench-ablation-meta: arch=any requires=none variant=bad hypothesis=\"x\"\n#include <stdio.h>\nstatic int leaked = 0;\n";
        let m = parse_variant_meta(Path::new("generic__bad.c"), bad, &hw);
        let (errs, _, _) = static_and_meta_audit(Path::new("generic__bad.c"), bad, &m, &hw);
        assert!(errs.len() >= 2, "expected static audit failures, got {errs:?}");
    }

    #[test]
    fn record_rejects_only_subset_and_init_scaffolds_cleanly() {
        let tmp = TempWorkDir::new("tb_abl_init_unit").unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("core")).unwrap();
        fs::write(root.join("core/tokbench_abi.h"), "// abi\n").unwrap();
        for p in [
            "u32_intersect",
            "utf8_validate",
            "varint_decode",
            "q4_gemv",
            "lz4_block_decode",
        ] {
            let pdir = root.join("problems").join(p);
            fs::create_dir_all(&pdir).unwrap();
            fs::write(pdir.join("spec.json"), "{}\n").unwrap();
        }

        let repo = KernelsRepo::discover(Some(root)).unwrap();
        let hw = mock_hw("arm64", &["neon"]);

        for p in [
            "u32_intersect",
            "utf8_validate",
            "varint_decode",
            "q4_gemv",
            "lz4_block_decode",
        ] {
            let init = run_init(
                &repo,
                InitAblationRequest {
                    problem: p,
                    ablation: "pilot_axis",
                    question: Some("Does axis X matter?"),
                    force: false,
                },
            )
            .unwrap();
            assert_eq!(init.files.len(), 4);
            let shown = run_show(&repo, &hw, p, "pilot_axis").unwrap();
            assert!(
                shown.readme.as_deref().unwrap_or("").contains("Does axis X matter?"),
                "expected readme excerpt in `ablation show` for {p}"
            );
            assert_eq!(shown.variants.len(), 1);
            assert_eq!(shown.variants[0].variant, "scalar");

            // infer_ablation_variant accepts variants/*.c and rejects harness.c / spec.json
            let vpath = root.join(format!("problems/{p}/ablations/pilot_axis/variants/generic__scalar.c"));
            let (ip, ia, ifile) = repo.infer_ablation_variant(&vpath).unwrap();
            assert_eq!((ip.as_str(), ia.as_str(), ifile.as_str()), (p, "pilot_axis", "generic__scalar.c"));
            let hpath = root.join(format!("problems/{p}/ablations/pilot_axis/harness.c"));
            assert!(repo.infer_ablation_variant(&hpath).is_err());
        }

        let err = run_ablation(
            &repo,
            &hw,
            "u32_intersect",
            "pilot_axis",
            Some("scalar"),
            true,
            None,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("cannot combine `--record` with `--only`"),
            "unexpected error: {err}"
        );
    }
}
