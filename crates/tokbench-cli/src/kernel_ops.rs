use crate::hw_probe::{HardwareProfile, probe_hardware};
use crate::kernel_meta::{
    KernelMeta, KernelTier, TargetScope, c_isa_flags, canonical_filename, parse_or_infer_meta,
    safe_rust_starter, validate_kernel_filename,
};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/* ============================================================================
 * Directory & Toolchain Discovery
 * ============================================================================ */

fn is_kernels_root(p: &Path) -> bool {
    p.join("core/tokbench_abi.h").is_file() && p.join("problems").is_dir()
}

pub fn resolve_kernels_dir(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if is_kernels_root(p) {
            return p
                .canonicalize()
                .map_err(|e| format!("canonicalize {}: {e}", p.display()));
        }
        return Err(format!(
            "`{}` is not a valid tokbench-kernels repository (missing core/tokbench_abi.h or problems/)",
            p.display()
        ));
    }

    let cwd = std::env::current_dir().map_err(|e| format!("cwd failed: {e}"))?;
    // 1. Walk up from CWD
    for anc in cwd.ancestors() {
        if is_kernels_root(anc) {
            return Ok(anc.to_path_buf());
        }
        let sibling = anc.join("tokbench-kernels");
        if is_kernels_root(&sibling) {
            return Ok(sibling);
        }
    }
    Err("could not locate tokbench-kernels directory; run inside tokbench-kernels or pass --kernels-dir".into())
}

pub fn list_problems(kernels_dir: &Path) -> Vec<String> {
    let mut probs = Vec::new();
    if let Ok(entries) = fs::read_dir(kernels_dir.join("problems")) {
        for e in entries.flatten() {
            let p = e.path();
            if p.join("spec.json").is_file() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    probs.push(name.to_string());
                }
            }
        }
    }
    probs.sort();
    probs
}

pub fn validate_problem_exists(kernels_dir: &Path, problem: &str) -> Result<PathBuf, String> {
    let pdir = kernels_dir.join("problems").join(problem);
    if !pdir.join("spec.json").is_file() {
        let avail = list_problems(kernels_dir).join(", ");
        return Err(format!("unknown problem `{problem}` (available: {avail})"));
    }
    Ok(pdir)
}

pub fn infer_problem_and_tier(
    kernels_dir: &Path,
    kernel_path: &Path,
) -> Result<(String, KernelTier), String> {
    let abs_root = kernels_dir
        .canonicalize()
        .map_err(|e| format!("canonicalize kernels_dir: {e}"))?;
    let abs_kernel = kernel_path
        .canonicalize()
        .map_err(|e| format!("kernel path `{}` not found: {e}", kernel_path.display()))?;
    let rel = abs_kernel.strip_prefix(&abs_root).map_err(|_| {
        format!(
            "kernel `{}` is outside kernels_dir `{}`",
            abs_kernel.display(),
            abs_root.display()
        )
    })?;
    let comps: Vec<&str> = rel
        .components()
        .map(|c| c.as_os_str().to_str().unwrap_or(""))
        .collect();
    if comps.len() == 4 && comps[0] == "problems" && comps[2] == "kernels" && comps[3] == "baseline.c" {
        return Ok((comps[1].to_string(), KernelTier::Baseline));
    }
    if comps.len() == 5 && comps[0] == "problems" && comps[2] == "kernels" {
        let tier = match comps[3] {
            "systems" => KernelTier::Systems,
            "safe" => KernelTier::Safe,
            other => {
                return Err(format!(
                    "kernel must live under `kernels/systems/` or `kernels/safe/`, found `{other}`"
                ));
            }
        };
        validate_problem_exists(&abs_root, comps[1])?;
        return Ok((comps[1].to_string(), tier));
    }
    Err(format!(
        "kernel path `{}` does not match `problems/<id>/kernels/{{systems,safe}}/<name>.{{c,rs}}`",
        rel.display()
    ))
}

fn shared_lib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    }
}

fn exe_suffix() -> &'static str {
    if cfg!(target_os = "windows") { ".exe" } else { "" }
}

fn native_cpu_flag() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "-march=native"
    } else {
        "-mcpu=native"
    }
}

fn normalize_rel_path(p: &Path) -> String {
    p.display().to_string().replace('\\', "/")
}

fn find_program(candidates: &[&str]) -> Option<String> {
    for prog in candidates {
        if Command::new(prog)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some((*prog).to_string());
        }
    }
    None
}

fn find_c_compiler() -> Result<String, String> {
    find_program(&["clang", "gcc"]).ok_or_else(|| "clang or gcc not found in PATH".to_string())
}

fn run_cc_with_native_fallback(cc: &str, args: &[String]) -> Result<std::process::Output, String> {
    let out = Command::new(cc)
        .args(args)
        .output()
        .map_err(|e| format!("failed to spawn `{cc}`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if args.iter().any(|a| a == "-mcpu=native") && stderr.contains("-mcpu=native") {
            let fallback: Vec<String> = args
                .iter()
                .map(|a| {
                    if a == "-mcpu=native" {
                        "-march=native".to_string()
                    } else {
                        a.clone()
                    }
                })
                .collect();
            return Command::new(cc)
                .args(&fallback)
                .output()
                .map_err(|e| format!("failed to spawn `{cc}`: {e}"));
        }
    }
    Ok(out)
}

struct TempWorkDir(PathBuf);

impl TempWorkDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut r = [0u8; 4];
        OsRng.fill_bytes(&mut r);
        let dir = std::env::temp_dir().join(format!(
            "{prefix}_{}_{}_{}",
            std::process::id(),
            ts,
            hex::encode(r)
        ));
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir temp {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/* ============================================================================
 * Native V0 Static Audit (matching scripts/ci_verify.py)
 * ============================================================================ */

pub fn strip_c_like_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0usize;
    let mut in_str = false;
    let mut in_char = false;
    while i < n {
        if in_str {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < n {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_char {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < n {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'\'' {
                in_char = false;
            }
            i += 1;
            continue;
        }
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        if bytes[i] == b'"' {
            in_str = true;
        } else if bytes[i] == b'\'' {
            in_char = true;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let hb = haystack.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || wb.len() > hb.len() {
        return false;
    }
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(word) {
        let abs = start + pos;
        let left_ok = abs == 0 || !is_ident(hb[abs - 1]);
        let right = abs + wb.len();
        let right_ok = right == hb.len() || !is_ident(hb[right]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn contains_call(haystack: &str, func: &str) -> bool {
    let hb = haystack.as_bytes();
    let fb = func.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(func) {
        let abs = start + pos;
        let left_ok = abs == 0 || !is_ident(hb[abs - 1]);
        if left_ok {
            let mut j = abs + fb.len();
            while j < hb.len() && hb[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < hb.len() && hb[j] == b'(' {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}

pub fn static_audit_c(src: &str) -> Vec<String> {
    let cleaned = strip_c_like_comments(src);
    let mut errs = Vec::new();

    for line in cleaned.lines() {
        let st = line.trim();
        if st.starts_with('#') && st.contains("include") {
            let banned_headers = [
                "stdio.h", "stdlib.h", "unistd.h", "fcntl.h", "dlfcn.h", "pthread.h", "signal.h",
                "time.h", "sys/",
            ];
            for h in banned_headers {
                if st.contains(&format!("<{h}")) || st.contains(&format!("\"{h}")) {
                    errs.push(format!("Banned system/IO/timing header: `{st}`"));
                }
            }
            if st.contains("reference.h") {
                errs.push(format!("Banned reference.h include: `{st}`"));
            }
        }
        if st.starts_with("static ")
            && !st.starts_with("static inline ")
            && !st.starts_with("static const ")
            && !st.contains('(')
        {
            errs.push(format!(
                "Mutable static variable forbidden: `{}`",
                &st[..st.len().min(60)]
            ));
        }
    }

    for call in [
        "system", "popen", "fork", "execl", "execlp", "execle", "execv", "execvp", "execve",
        "dlopen", "mmap", "mprotect", "fopen", "open", "read", "write", "socket", "connect",
    ] {
        if contains_call(&cleaned, call) {
            errs.push(format!("Banned syscall/IO call: `{call}(...)`"));
        }
    }
    for timer in [
        "clock_gettime",
        "gettimeofday",
        "mach_absolute_time",
        "mach_continuous_time",
        "__rdtsc",
        "rdtsc",
    ] {
        if contains_word(&cleaned, timer) {
            errs.push(format!("Banned timer access: `{timer}`"));
        }
    }
    for asm_kw in ["__asm__", "__asm", "asm"] {
        if contains_call(&cleaned, asm_kw)
            || cleaned.contains(&format!("{asm_kw} volatile"))
            || cleaned.contains(&format!("{asm_kw} __volatile__"))
        {
            errs.push("Inline assembly forbidden in Systems tier".into());
            break;
        }
    }
    if cleaned.contains("__attribute__") && cleaned.contains("constructor") {
        errs.push("Banned constructor attribute".into());
    }
    errs
}

pub fn static_audit_rust(src: &str) -> Vec<String> {
    let cleaned = strip_c_like_comments(src);
    let mut errs = Vec::new();
    if !src.contains("#![forbid(unsafe_code)]") {
        errs.push("Safe Rust kernel must declare `#![forbid(unsafe_code)]` at crate root".into());
    }
    if contains_word(&cleaned, "unsafe") {
        errs.push("`unsafe` keyword forbidden in Safe Rust tier".into());
    }
    for mod_path in [
        "std::fs",
        "std::net",
        "std::process",
        "std::time",
        "std::env",
        "std::os",
        "std::ffi",
    ] {
        if cleaned.contains(mod_path) {
            errs.push(format!("Banned std I/O/OS/time module: `{mod_path}`"));
        }
    }
    if cleaned.contains("extern \"C\"") {
        errs.push("Direct `extern \"C\"` forbidden in Safe Rust kernel (provided by frozen bridge)".into());
    }
    for global in ["OnceLock", "LazyLock", "Mutex", "RwLock", "Atomic"] {
        if cleaned.contains(global) {
            errs.push(format!("Mutable global/atomic state forbidden in Safe kernel: `{global}`"));
        }
    }
    errs
}

/* ============================================================================
 * Shared Library & Race Runner Build Helpers
 * ============================================================================ */

pub fn build_shared_lib(
    kernels_dir: &Path,
    problem: &str,
    tier: KernelTier,
    meta: &KernelMeta,
    hw: &HardwareProfile,
    kernel_path: &Path,
    out_lib: &Path,
) -> Result<(), String> {
    let core_dir = kernels_dir.join("core");
    if tier == KernelTier::Safe {
        let rustc = find_program(&["rustc"]).ok_or_else(|| "rustc not found in PATH".to_string())?;
        let bridge = core_dir.join("safe_ffi").join(format!("{problem}_bridge.rs"));
        if !bridge.is_file() {
            return Err(format!("missing Safe Rust FFI bridge: {}", bridge.display()));
        }
        let tmp = TempWorkDir::new("tb_rs_so")?;
        let rlib = tmp.path().join("libpb_kernel.rlib");

        let r1 = Command::new(&rustc)
            .args([
                "--edition=2024",
                "--crate-name=pb_kernel",
                "--crate-type=rlib",
                "-C",
                "opt-level=3",
                "-C",
                "target-cpu=native",
                "-F",
                "unsafe_code",
            ])
            .arg(kernel_path)
            .arg("-o")
            .arg(&rlib)
            .output()
            .map_err(|e| format!("spawn rustc: {e}"))?;
        if !r1.status.success() {
            return Err(format!(
                "rustc Safe kernel build failed:\n{}",
                String::from_utf8_lossy(&r1.stderr)
            ));
        }

        let r2 = Command::new(&rustc)
            .args([
                "--edition=2024",
                "--crate-name=pb_bridge",
                "--crate-type=cdylib",
                "-C",
                "opt-level=3",
                "-C",
                "target-cpu=native",
                "--extern",
            ])
            .arg(format!("pb_kernel={}", rlib.display()))
            .arg(&bridge)
            .arg("-o")
            .arg(out_lib)
            .output()
            .map_err(|e| format!("spawn rustc bridge: {e}"))?;
        if !r2.status.success() {
            return Err(format!(
                "rustc cdylib bridge build failed:\n{}",
                String::from_utf8_lossy(&r2.stderr)
            ));
        }
        Ok(())
    } else {
        let cc = find_c_compiler()?;
        let mut args = vec![
            "-std=c11".to_string(),
            "-O3".to_string(),
            "-shared".to_string(),
            native_cpu_flag().to_string(),
        ];
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".to_string());
        } else {
            args.push("-fPIC".to_string());
        }
        args.extend(c_isa_flags(&meta.arch, &meta.requires, &hw.os));
        args.push(format!("-I{}", core_dir.display()));
        args.push(kernel_path.display().to_string());
        if !cfg!(target_os = "windows") {
            args.push("-lm".to_string());
        }
        args.push("-o".to_string());
        args.push(out_lib.display().to_string());

        let out = run_cc_with_native_fallback(&cc, &args)?;
        if !out.status.success() {
            return Err(format!(
                "C shared library build failed for {}:\n{}",
                kernel_path.display(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    }
}

pub fn ensure_race_runner(kernels_dir: &Path) -> Result<PathBuf, String> {
    let build_dir = kernels_dir.join("build");
    fs::create_dir_all(&build_dir).map_err(|e| format!("mkdir build/: {e}"))?;
    let runner = build_dir.join(format!("race_runner{}", exe_suffix()));
    let src = kernels_dir.join("core/race_runner.c");
    let deps = [
        src.clone(),
        kernels_dir.join("core/tokbench_abi.h"),
        kernels_dir.join("core/burst_harness.h"),
        kernels_dir.join("core/verifier_common.h"),
    ];

    let needs_rebuild = if !runner.is_file() {
        true
    } else {
        let bin_mtime = fs::metadata(&runner).and_then(|m| m.modified()).ok();
        deps.iter().any(|d| {
            let dm = fs::metadata(d).and_then(|m| m.modified()).ok();
            match (bin_mtime, dm) {
                (Some(b), Some(s)) => s > b,
                _ => true,
            }
        })
    };

    if needs_rebuild {
        let cc = find_c_compiler()?;
        let mut args = vec![
            "-std=c11".to_string(),
            "-O3".to_string(),
            native_cpu_flag().to_string(),
        ];
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".to_string());
        }
        args.extend([
            format!("-I{}", kernels_dir.join("core").display()),
            format!("-I{}", kernels_dir.display()),
            src.display().to_string(),
        ]);
        if !cfg!(target_os = "windows") {
            args.push("-lm".to_string());
            args.push("-ldl".to_string());
        }
        args.push("-o".to_string());
        args.push(runner.display().to_string());
        let out = run_cc_with_native_fallback(&cc, &args)?;
        if !out.status.success() {
            return Err(format!(
                "failed to build race_runner:\n{}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    Ok(runner)
}

/* ============================================================================
 * Automatic Champion Discovery
 * ============================================================================ */

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateKernel {
    pub path: String,
    pub kernel_name: String,
    pub tier: String,
    pub target: String,
    pub arch: String,
    pub requires: Vec<String>,
    pub match_rank: u8,
    pub manifest_champion: bool,
}

fn load_manifest_champions(kernels_dir: &Path, problem: &str) -> Vec<(String, String)> {
    let mpath = kernels_dir.join("build/release_manifest.json");
    let Ok(raw) = fs::read_to_string(&mpath) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let mut champs = Vec::new();
    if let Some(arr) = val.get("artifacts").and_then(|v| v.as_array()) {
        for item in arr {
            let p = item.get("problem").and_then(|v| v.as_str()).unwrap_or("");
            let is_c = item.get("champion").and_then(|v| v.as_bool()).unwrap_or(false);
            if p == problem && is_c {
                if let (Some(t), Some(k)) = (
                    item.get("tier").and_then(|v| v.as_str()),
                    item.get("kernel_name").and_then(|v| v.as_str()),
                ) {
                    champs.push((t.to_string(), k.to_string()));
                }
            }
        }
    }
    champs
}

pub fn discover_compatible_candidates(
    kernels_dir: &Path,
    problem: &str,
    tier_filter: Option<KernelTier>,
    hw: &HardwareProfile,
    exclude_path: Option<&Path>,
) -> Result<Vec<CandidateKernel>, String> {
    let pdir = validate_problem_exists(kernels_dir, problem)?;
    let abs_root = kernels_dir
        .canonicalize()
        .map_err(|e| format!("canonicalize kernels_dir: {e}"))?;
    let exclude_abs = exclude_path.and_then(|p| p.canonicalize().ok());
    let manifest_champs = load_manifest_champions(&abs_root, problem);

    let mut files: Vec<(PathBuf, KernelTier)> = Vec::new();
    let baseline = pdir.join("kernels/baseline.c");
    if baseline.is_file() {
        files.push((baseline, KernelTier::Baseline));
    }
    if matches!(tier_filter, None | Some(KernelTier::Systems)) {
        if let Ok(rd) = fs::read_dir(pdir.join("kernels/systems")) {
            let mut list: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("c"))
                .collect();
            list.sort();
            for p in list {
                files.push((p, KernelTier::Systems));
            }
        }
    }
    if matches!(tier_filter, None | Some(KernelTier::Safe)) {
        if let Ok(rd) = fs::read_dir(pdir.join("kernels/safe")) {
            let mut list: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("rs"))
                .collect();
            list.sort();
            for p in list {
                files.push((p, KernelTier::Safe));
            }
        }
    }

    let mut candidates = Vec::new();
    for (fp, tier) in files {
        let abs_fp = fp.canonicalize().unwrap_or_else(|_| fp.clone());
        if exclude_abs.as_ref() == Some(&abs_fp) {
            continue;
        }
        let Ok(src) = fs::read_to_string(&abs_fp) else {
            continue;
        };
        let meta = parse_or_infer_meta(&abs_fp, &src, tier);
        if !hw.supports_arch(&meta.arch) || !hw.supports_all_requires(&meta.requires) {
            continue;
        }
        let rank = hw.target_match_rank(&meta.target);
        if rank == 0 {
            continue;
        }
        let rel = normalize_rel_path(abs_fp.strip_prefix(&abs_root).unwrap_or(&abs_fp));
        let kname = abs_fp
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        let is_mc = manifest_champs
            .iter()
            .any(|(t, k)| t == tier.as_str() && k == &kname);
        candidates.push(CandidateKernel {
            path: rel,
            kernel_name: kname,
            tier: tier.as_str().to_string(),
            target: meta.target,
            arch: meta.arch,
            requires: meta.requires,
            match_rank: rank,
            manifest_champion: is_mc,
        });
    }

    // Sort: highest match_rank -> prefer requested/non-baseline tier over baseline -> manifest champion -> name
    candidates.sort_by(|a, b| {
        b.match_rank
            .cmp(&a.match_rank)
            .then_with(|| (b.tier != "baseline").cmp(&(a.tier != "baseline")))
            .then_with(|| b.manifest_champion.cmp(&a.manifest_champion))
            .then_with(|| a.kernel_name.cmp(&b.kernel_name))
    });
    Ok(candidates)
}

/// Picks the single best champion kernel for this CPU.
/// If multiple candidates tie at the top rank (and `live_tiebreak` is true or no manifest champion is marked),
/// runs `race_runner` head-to-head between them to elect the true fastest champion on this silicon.
pub fn select_champion_for_host(
    kernels_dir: &Path,
    problem: &str,
    tier_filter: Option<KernelTier>,
    hw: &HardwareProfile,
    exclude_path: Option<&Path>,
    live_tiebreak: bool,
) -> Result<(CandidateKernel, Vec<CandidateKernel>), String> {
    let candidates = discover_compatible_candidates(kernels_dir, problem, tier_filter, hw, exclude_path)?;
    if candidates.is_empty() {
        return Err(format!("no compatible kernels found for `{problem}`"));
    }
    let top_rank = candidates[0].match_rank;
    let top_tier_non_base = candidates[0].tier != "baseline";
    let tied: Vec<&CandidateKernel> = candidates
        .iter()
        .filter(|c| c.match_rank == top_rank && (c.tier != "baseline") == top_tier_non_base)
        .collect();

    if tied.len() == 1 {
        return Ok((tied[0].clone(), candidates));
    }

    // If not forcing live tiebreak and exactly one tied candidate is marked champion in release_manifest, use it.
    if !live_tiebreak {
        let marked: Vec<&CandidateKernel> = tied.iter().copied().filter(|c| c.manifest_champion).collect();
        if marked.len() == 1 {
            return Ok((marked[0].clone(), candidates));
        }
    }

    // Live tournament among tied candidates at top specificity rank!
    let mut best = tied[0].clone();
    for contender in tied.iter().skip(1) {
        let a_path = kernels_dir.join(&best.path);
        let b_path = kernels_dir.join(&contender.path);
        if let Ok(res) = run_race_internal(kernels_dir, problem, &a_path, &b_path, hw) {
            if res.median_ratio > 1.0 {
                best = (*contender).clone();
            }
        }
    }
    Ok((best, candidates))
}

/* ============================================================================
 * Command 1: `tokbench new`
 * ============================================================================ */

#[derive(Debug, Serialize)]
pub struct NewKernelOutput {
    pub created: String,
    pub problem: String,
    pub tier: String,
    pub meta_line: String,
    pub meta: KernelMeta,
    pub seeded_from: String,
    pub champion_to_beat: CandidateKernel,
    pub next_steps: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_new(
    kernels_dir: &Path,
    problem: &str,
    strategy: &str,
    tier_str: &str,
    scope_opt: Option<&str>,
    requires_opt: Option<&str>,
    model_opt: Option<&str>,
    author_opt: Option<&str>,
    from_opt: Option<&str>,
    force: bool,
) -> Result<NewKernelOutput, String> {
    let pdir = validate_problem_exists(kernels_dir, problem)?;
    let tier = KernelTier::from_str(tier_str)?;
    if tier == KernelTier::Baseline {
        return Err("cannot create a `baseline` kernel; use `--tier systems` or `--tier safe`".into());
    }

    let hw = probe_hardware();
    let scope = match scope_opt {
        Some(s) => TargetScope::from_str(s)?,
        None => match tier {
            KernelTier::Systems => TargetScope::Sku,
            KernelTier::Safe => TargetScope::Generic,
            KernelTier::Baseline => TargetScope::Generic,
        },
    };
    let requires_override = requires_opt.map(|csv| {
        csv.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    });
    let model = model_opt
        .map(|s| s.to_string())
        .or_else(|| std::env::var("TOKBENCH_MODEL").ok())
        .unwrap_or_else(|| "agent".into());
    let author = author_opt
        .map(|s| s.to_string())
        .or_else(|| std::env::var("TOKBENCH_AUTHOR").ok())
        .or_else(|| detect_git_handle(kernels_dir))
        .unwrap_or_else(|| "@local".into());

    let meta = KernelMeta::from_hardware(&hw, tier, scope, requires_override, model, author)?;
    let fname = canonical_filename(&hw, tier, scope, strategy)?;
    let out_dir = pdir.join("kernels").join(tier.as_str());
    fs::create_dir_all(&out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    let out_path = out_dir.join(&fname);
    if out_path.exists() && !force {
        return Err(format!(
            "kernel `{}` already exists (pass `--force` to overwrite or choose another strategy name)",
            out_path.display()
        ));
    }

    let (champion, _) = select_champion_for_host(kernels_dir, problem, Some(tier), &hw, None, false)?;

    // Build initial file contents: `--from champion`, `--from <path>`, or baseline/starter stub
    let (content, seeded_from) = match from_opt {
        Some("champion") => {
            let src_path = kernels_dir.join(&champion.path);
            let raw = fs::read_to_string(&src_path)
                .map_err(|e| format!("read champion {}: {e}", src_path.display()))?;
            (replace_or_prepend_meta_header(&raw, &meta), champion.path.clone())
        }
        Some(custom) => {
            let src_path = if Path::new(custom).is_absolute() {
                PathBuf::from(custom)
            } else {
                kernels_dir.join(custom)
            };
            let raw = fs::read_to_string(&src_path)
                .map_err(|e| format!("read template {}: {e}", src_path.display()))?;
            (replace_or_prepend_meta_header(&raw, &meta), custom.to_string())
        }
        None => {
            if tier == KernelTier::Systems {
                let base_path = pdir.join("kernels/baseline.c");
                let raw = fs::read_to_string(&base_path)
                    .map_err(|e| format!("read baseline.c: {e}"))?;
                (
                    replace_or_prepend_meta_header(&raw, &meta),
                    format!("problems/{problem}/kernels/baseline.c"),
                )
            } else {
                (safe_rust_starter(problem, &meta)?, "builtin_safe_starter".into())
            }
        }
    };

    fs::write(&out_path, &content).map_err(|e| format!("write {}: {e}", out_path.display()))?;
    let rel_created = normalize_rel_path(out_path.strip_prefix(kernels_dir).unwrap_or(&out_path));

    let next_steps = vec![
        format!("Edit the algorithm body in `{rel_created}` (keep line 1 `// tokbench-meta:` intact)"),
        format!("tokbench verify --strict-meta {rel_created}"),
        format!("tokbench race {rel_created}"),
        "tokbench check-pr".to_string(),
    ];

    Ok(NewKernelOutput {
        created: rel_created,
        problem: problem.to_string(),
        tier: tier.as_str().to_string(),
        meta_line: meta.format_header_line(),
        meta,
        seeded_from,
        champion_to_beat: champion,
        next_steps,
    })
}

fn replace_or_prepend_meta_header(src: &str, meta: &KernelMeta) -> String {
    let header = meta.format_header_line();
    let mut lines: Vec<&str> = src.lines().collect();
    if let Some(first) = lines.first() {
        let t = first.trim();
        if t.starts_with("// tokbench-meta:") || t.starts_with("//tokbench-meta:") {
            lines[0] = &header;
            let mut joined = lines.join("\n");
            joined.push('\n');
            return joined;
        }
    }
    format!("{header}\n{src}")
}

fn detect_git_handle(kernels_dir: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["-C", &kernels_dir.display().to_string(), "config", "user.name"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/* ============================================================================
 * Command 2: `tokbench verify` (Native Rust V0 + Meta + V1)
 * ============================================================================ */

#[derive(Debug, Serialize)]
pub struct VerifyOutput {
    pub ok: bool,
    pub problem: String,
    pub tier: String,
    pub kernel: String,
    pub meta: KernelMeta,
    pub stage: String,
    pub rung: String,
    pub v1: Option<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

pub fn cmd_verify(
    kernels_dir: &Path,
    kernel_path: &Path,
    strict_meta: bool,
) -> Result<VerifyOutput, String> {
    let resolved = if kernel_path.is_file() {
        kernel_path.to_path_buf()
    } else {
        kernels_dir.join(kernel_path)
    };
    let (problem, tier) = infer_problem_and_tier(kernels_dir, &resolved)?;
    let pdir = kernels_dir.join("problems").join(&problem);
    let core_dir = kernels_dir.join("core");
    let kname = resolved
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();

    let src = fs::read_to_string(&resolved)
        .map_err(|e| format!("read {}: {e}", resolved.display()))?;
    let meta = parse_or_infer_meta(&resolved, &src, tier);
    let hw = probe_hardware();

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if tier != KernelTier::Baseline {
        if let Err(e) = validate_kernel_filename(&resolved, tier) {
            errors.push(e);
        }
        let meta_errs = meta.validate(tier, strict_meta);
        if strict_meta {
            errors.extend(meta_errs);
        } else {
            for e in meta_errs {
                warnings.push(e);
            }
            if !meta.explicit_header {
                warnings.push("Legacy kernel missing `// tokbench-meta:` header (required for new PRs)".into());
            } else if !meta.has_arch_and_requires {
                warnings.push("Legacy `// tokbench-meta:` missing `arch=` and `requires=` (recommended/required for new PRs)".into());
            }
        }
    }

    if !hw.supports_arch(&meta.arch) {
        errors.push(format!(
            "Kernel targets `arch={}`, incompatible with host `arch={}`",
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
        errors.push(format!(
            "Kernel requires unsupported host ISA features: {}",
            missing.join(",")
        ));
    }

    if !errors.is_empty() {
        return Ok(VerifyOutput {
            ok: false,
            problem,
            tier: tier.as_str().into(),
            kernel: kname,
            meta,
            stage: "metadata_audit".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors,
        });
    }

    // Static audit
    let audit_errs = if tier == KernelTier::Safe {
        static_audit_rust(&src)
    } else {
        static_audit_c(&src)
    };
    if !audit_errs.is_empty() {
        return Ok(VerifyOutput {
            ok: false,
            problem,
            tier: tier.as_str().into(),
            kernel: kname,
            meta,
            stage: "static_audit".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors: audit_errs,
        });
    }

    let verifier_c = pdir.join("verifier.c");
    let cc = find_c_compiler()?;
    let seed1 = format!("{:016x}", OsRng.next_u64());
    let seed2 = format!("{:016x}", OsRng.next_u64());
    let tmp = TempWorkDir::new("tb_verify")?;

    if tier != KernelTier::Safe {
        let san_bin = tmp.path().join(format!("v_san{}", exe_suffix()));
        let opt_bin = tmp.path().join(format!("v_opt{}", exe_suffix()));
        let isa_flags = c_isa_flags(&meta.arch, &meta.requires, &hw.os);

        // Stage 1: ASan + UBSan + Guard Page (on Windows, falls back to -O1 -g + VirtualProtect Guard Page if ASan runtime is absent)
        let mut c1_args = vec![
            "-std=c11".into(),
            "-O1".into(),
            "-g".into(),
            native_cpu_flag().into(),
            "-fsanitize=address,undefined".into(),
            "-fno-sanitize-recover=all".into(),
            "-fno-omit-frame-pointer".into(),
        ];
        if cfg!(target_os = "windows") {
            c1_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        }
        c1_args.extend(isa_flags.clone());
        c1_args.extend([
            format!("-I{}", core_dir.display()),
            format!("-I{}", pdir.display()),
            verifier_c.display().to_string(),
            resolved.display().to_string(),
        ]);
        if !cfg!(target_os = "windows") {
            c1_args.push("-lm".into());
        }
        c1_args.extend(["-o".into(), san_bin.display().to_string()]);
        let mut c1 = run_cc_with_native_fallback(&cc, &c1_args)?;
        if !c1.status.success() && cfg!(target_os = "windows") {
            warnings.push("ASan/UBSan runtime unavailable on Windows toolchain; running -O1 -g + VirtualProtect guard-page check".into());
            let mut fallback_args = vec![
                "-std=c11".into(),
                "-O1".into(),
                "-g".into(),
                native_cpu_flag().into(),
                "-D_CRT_SECURE_NO_WARNINGS".into(),
            ];
            fallback_args.extend(isa_flags.clone());
            fallback_args.extend([
                format!("-I{}", core_dir.display()),
                format!("-I{}", pdir.display()),
                verifier_c.display().to_string(),
                resolved.display().to_string(),
                "-o".into(),
                san_bin.display().to_string(),
            ]);
            c1 = run_cc_with_native_fallback(&cc, &fallback_args)?;
        }
        if !c1.status.success() {
            return Ok(VerifyOutput {
                ok: false,
                problem,
                tier: tier.as_str().into(),
                kernel: kname,
                meta,
                stage: "compile_san".into(),
                rung: "V0".into(),
                v1: None,
                warnings,
                errors: vec![String::from_utf8_lossy(&c1.stderr).trim().to_string()],
            });
        }
        let r1 = Command::new(&san_bin)
            .arg(&seed1)
            .output()
            .map_err(|e| format!("run v_san: {e}"))?;
        if !r1.status.success() {
            let msg = format!(
                "{}{}",
                String::from_utf8_lossy(&r1.stderr),
                String::from_utf8_lossy(&r1.stdout)
            );
            return Ok(VerifyOutput {
                ok: false,
                problem,
                tier: tier.as_str().into(),
                kernel: kname,
                meta,
                stage: "run_san".into(),
                rung: "V0".into(),
                v1: None,
                warnings,
                errors: vec![msg.trim().to_string()],
            });
        }

        // Stage 2: -O3 + Guard Page + second blind seed
        let mut c2_args = vec!["-std=c11".into(), "-O3".into(), native_cpu_flag().into()];
        if cfg!(target_os = "windows") {
            c2_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        }
        c2_args.extend(isa_flags.clone());
        c2_args.extend([
            format!("-I{}", core_dir.display()),
            format!("-I{}", pdir.display()),
            verifier_c.display().to_string(),
            resolved.display().to_string(),
        ]);
        if !cfg!(target_os = "windows") {
            c2_args.push("-lm".into());
        }
        c2_args.extend(["-o".into(), opt_bin.display().to_string()]);
        let c2 = run_cc_with_native_fallback(&cc, &c2_args)?;
        if !c2.status.success() {
            return Ok(VerifyOutput {
                ok: false,
                problem,
                tier: tier.as_str().into(),
                kernel: kname,
                meta,
                stage: "compile_opt".into(),
                rung: "V0".into(),
                v1: None,
                warnings,
                errors: vec![String::from_utf8_lossy(&c2.stderr).trim().to_string()],
            });
        }
        let r2 = Command::new(&opt_bin)
            .arg(&seed2)
            .output()
            .map_err(|e| format!("run v_opt: {e}"))?;
        if !r2.status.success() {
            let msg = format!(
                "{}{}",
                String::from_utf8_lossy(&r2.stderr),
                String::from_utf8_lossy(&r2.stdout)
            );
            return Ok(VerifyOutput {
                ok: false,
                problem,
                tier: tier.as_str().into(),
                kernel: kname,
                meta,
                stage: "run_opt".into(),
                rung: "V0".into(),
                v1: None,
                warnings,
                errors: vec![msg.trim().to_string()],
            });
        }

        // Optional V1: llvm-mca
        let mut v1_note = Some("llvm-mca not installed (skipped locally)".to_string());
        if let Some(mca_bin) = find_program(&["llvm-mca"]) {
            let asm_s = tmp.path().join("k.s");
            let mut s_args = vec!["-std=c11".into(), "-O3".into(), native_cpu_flag().into(), "-S".into()];
            s_args.extend(isa_flags);
            s_args.extend([
                format!("-I{}", core_dir.display()),
                resolved.display().to_string(),
                "-o".into(),
                asm_s.display().to_string(),
            ]);
            if run_cc_with_native_fallback(&cc, &s_args)
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                if let Ok(mca) = Command::new(&mca_bin).arg(&asm_s).output() {
                    if mca.status.success() {
                        for ln in String::from_utf8_lossy(&mca.stdout).lines() {
                            if ln.contains("Block RThroughput") || ln.contains("IPC:") {
                                v1_note = Some(ln.trim().to_string());
                                break;
                            }
                        }
                    }
                }
            }
        }

        return Ok(VerifyOutput {
            ok: true,
            problem,
            tier: tier.as_str().into(),
            kernel: kname,
            meta,
            stage: "passed".into(),
            rung: "V0".into(),
            v1: v1_note,
            warnings,
            errors: Vec::new(),
        });
    }

    // Safe Rust tier: rustc -F unsafe_code + frozen bridge + C guard-page verifier
    let rustc = find_program(&["rustc"]).ok_or_else(|| "rustc not found in PATH".to_string())?;
    let bridge = core_dir.join("safe_ffi").join(format!("{problem}_bridge.rs"));
    let rlib = tmp.path().join("libpb_kernel.rlib");
    let alib = tmp.path().join(if cfg!(target_os = "windows") {
        "pb_bridge.lib"
    } else {
        "libpb_bridge.a"
    });
    let vbin = tmp.path().join(format!("v_rs{}", exe_suffix()));

    let rc1 = Command::new(&rustc)
        .args([
            "--edition=2024",
            "--crate-name=pb_kernel",
            "--crate-type=rlib",
            "-C",
            "opt-level=3",
            "-C",
            "target-cpu=native",
            "-F",
            "unsafe_code",
        ])
        .arg(&resolved)
        .arg("-o")
        .arg(&rlib)
        .output()
        .map_err(|e| format!("spawn rustc: {e}"))?;
    if !rc1.status.success() {
        return Ok(VerifyOutput {
            ok: false,
            problem,
            tier: "safe".into(),
            kernel: kname,
            meta,
            stage: "rustc_safe_kernel".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors: vec![String::from_utf8_lossy(&rc1.stderr).trim().to_string()],
        });
    }

    let rc2 = Command::new(&rustc)
        .args([
            "--edition=2024",
            "--crate-name=pb_bridge",
            "--crate-type=staticlib",
            "-C",
            "opt-level=3",
            "-C",
            "target-cpu=native",
            "--extern",
        ])
        .arg(format!("pb_kernel={}", rlib.display()))
        .arg(&bridge)
        .arg("-o")
        .arg(&alib)
        .output()
        .map_err(|e| format!("spawn rustc bridge: {e}"))?;
    if !rc2.status.success() {
        return Ok(VerifyOutput {
            ok: false,
            problem,
            tier: "safe".into(),
            kernel: kname,
            meta,
            stage: "rustc_bridge".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors: vec![String::from_utf8_lossy(&rc2.stderr).trim().to_string()],
        });
    }

    let mut c3_args = vec![
        "-std=c11".into(),
        "-O2".into(),
        native_cpu_flag().into(),
    ];
    if cfg!(target_os = "windows") {
        c3_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
    }
    c3_args.extend([
        format!("-I{}", core_dir.display()),
        format!("-I{}", pdir.display()),
        verifier_c.display().to_string(),
        alib.display().to_string(),
    ]);
    if cfg!(target_os = "windows") {
        c3_args.extend([
            "-lws2_32".into(),
            "-luserenv".into(),
            "-lbcrypt".into(),
            "-lntdll".into(),
            "-ladvapi32".into(),
        ]);
    } else {
        c3_args.extend(["-lm".into(), "-lpthread".into(), "-ldl".into()]);
    }
    c3_args.extend(["-o".into(), vbin.display().to_string()]);
    let c3 = run_cc_with_native_fallback(&cc, &c3_args)?;
    if !c3.status.success() {
        return Ok(VerifyOutput {
            ok: false,
            problem,
            tier: "safe".into(),
            kernel: kname,
            meta,
            stage: "link_verifier".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors: vec![String::from_utf8_lossy(&c3.stderr).trim().to_string()],
        });
    }

    for sd in [&seed1, &seed2] {
        let run = Command::new(&vbin)
            .arg(sd)
            .output()
            .map_err(|e| format!("run v_rs: {e}"))?;
        if !run.status.success() {
            let msg = format!(
                "{}{}",
                String::from_utf8_lossy(&run.stderr),
                String::from_utf8_lossy(&run.stdout)
            );
            return Ok(VerifyOutput {
                ok: false,
                problem,
                tier: "safe".into(),
                kernel: kname,
                meta,
                stage: "run_verifier".into(),
                rung: "V0".into(),
                v1: None,
                warnings,
                errors: vec![msg.trim().to_string()],
            });
        }
    }

    Ok(VerifyOutput {
        ok: true,
        problem,
        tier: "safe".into(),
        kernel: kname,
        meta,
        stage: "passed".into(),
        rung: "V0".into(),
        v1: Some("rustc -F unsafe_code + guard_page".into()),
        warnings,
        errors: Vec::new(),
    })
}

/* ============================================================================
 * Command 3: `tokbench race` (Auto-Build C/Rust + Auto-Champion + ABABAB)
 * ============================================================================ */

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceRunnerRaw {
    pub problem: String,
    pub pairs: i32,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub peak_a_ns: f64,
    pub peak_b_ns: f64,
    pub p50_a_ns: f64,
    pub p50_b_ns: f64,
    pub wins_b: i32,
    pub promotion_threshold: f64,
    pub promoted_v2_ok: bool,
}

#[derive(Debug, Serialize)]
pub struct RaceOutput {
    pub problem: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub champion: String,
    pub challenger: String,
    pub pairs: i32,
    pub champion_p50_ms: f64,
    pub challenger_p50_ms: f64,
    pub champion_peak_ms: f64,
    pub challenger_peak_ms: f64,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub wins_challenger: i32,
    pub promotion_threshold: f64,
    pub promoted: bool,
}

fn prepare_lib_for_race(
    kernels_dir: &Path,
    problem: &str,
    input_path: &Path,
    hw: &HardwareProfile,
    tmp_dir: &Path,
    tag: &str,
) -> Result<PathBuf, String> {
    let resolved = if input_path.is_file() {
        input_path.to_path_buf()
    } else {
        kernels_dir.join(input_path)
    };
    if !resolved.is_file() {
        return Err(format!("kernel or library `{}` not found", input_path.display()));
    }
    let ext = resolved
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "dylib" | "so" | "dll") {
        return Ok(resolved);
    }
    let (inferred_prob, tier) = infer_problem_and_tier(kernels_dir, &resolved)?;
    if inferred_prob != problem {
        return Err(format!(
            "`{}` belongs to problem `{inferred_prob}`, not `{problem}`",
            resolved.display()
        ));
    }
    let src = fs::read_to_string(&resolved)
        .map_err(|e| format!("read {}: {e}", resolved.display()))?;
    let meta = parse_or_infer_meta(&resolved, &src, tier);
    let out_lib = tmp_dir.join(format!("{tag}.{}", shared_lib_ext()));
    build_shared_lib(kernels_dir, problem, tier, &meta, hw, &resolved, &out_lib)?;
    Ok(out_lib)
}

fn run_race_internal(
    kernels_dir: &Path,
    problem: &str,
    champion_input: &Path,
    challenger_input: &Path,
    hw: &HardwareProfile,
) -> Result<RaceRunnerRaw, String> {
    let runner = ensure_race_runner(kernels_dir)?;
    let tmp = TempWorkDir::new("tb_race")?;
    let lib_a = prepare_lib_for_race(kernels_dir, problem, champion_input, hw, tmp.path(), "champ")?;
    let lib_b = prepare_lib_for_race(kernels_dir, problem, challenger_input, hw, tmp.path(), "chall")?;

    let out = Command::new(&runner)
        .arg(problem)
        .arg(&lib_a)
        .arg(&lib_b)
        .output()
        .map_err(|e| format!("exec race_runner: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "race_runner failed:\n{}{}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<RaceRunnerRaw>(&stdout)
        .map_err(|e| format!("parse race_runner JSON failed: {e}\nraw:\n{stdout}"))
}

pub fn cmd_race(
    kernels_dir: &Path,
    problem_opt: Option<&str>,
    challenger_path: &Path,
    champion_opt: Option<&Path>,
    tier_opt: Option<&str>,
) -> Result<RaceOutput, String> {
    let hw = probe_hardware();
    let resolved_challenger = if challenger_path.is_file() {
        challenger_path.to_path_buf()
    } else {
        kernels_dir.join(challenger_path)
    };

    let (problem, inferred_tier) = match problem_opt {
        Some(p) => {
            validate_problem_exists(kernels_dir, p)?;
            let t = infer_problem_and_tier(kernels_dir, &resolved_challenger)
                .ok()
                .map(|(_, t)| t);
            (p.to_string(), t)
        }
        None => {
            let (p, t) = infer_problem_and_tier(kernels_dir, &resolved_challenger)?;
            (p, Some(t))
        }
    };

    let tier_filter = match tier_opt {
        Some(ts) => Some(KernelTier::from_str(ts)?),
        None => inferred_tier.filter(|t| *t != KernelTier::Baseline),
    };

    let (champion_path, champion_label) = match champion_opt {
        Some(c) => {
            let p = if c.is_file() {
                c.to_path_buf()
            } else {
                kernels_dir.join(c)
            };
            let lbl = p
                .strip_prefix(kernels_dir)
                .unwrap_or(&p)
                .display()
                .to_string();
            (p, lbl)
        }
        None => {
            let (champ, _) = select_champion_for_host(
                kernels_dir,
                &problem,
                tier_filter,
                &hw,
                Some(&resolved_challenger),
                false,
            )?;
            (kernels_dir.join(&champ.path), champ.path)
        }
    };

    let raw = run_race_internal(kernels_dir, &problem, &champion_path, &resolved_challenger, &hw)?;
    let chall_label = normalize_rel_path(resolved_challenger.strip_prefix(kernels_dir).unwrap_or(&resolved_challenger));

    Ok(RaceOutput {
        problem,
        cpu_model: hw.cpu_model,
        sku_id: hw.sku_id,
        champion: champion_label,
        challenger: chall_label,
        pairs: raw.pairs,
        champion_p50_ms: ((raw.p50_a_ns / 1e6) * 1000.0).round() / 1000.0,
        challenger_p50_ms: ((raw.p50_b_ns / 1e6) * 1000.0).round() / 1000.0,
        champion_peak_ms: ((raw.peak_a_ns / 1e6) * 1000.0).round() / 1000.0,
        challenger_peak_ms: ((raw.peak_b_ns / 1e6) * 1000.0).round() / 1000.0,
        median_ratio: raw.median_ratio,
        ci95_low: raw.ci95_low,
        ci95_high: raw.ci95_high,
        wins_challenger: raw.wins_b,
        promotion_threshold: raw.promotion_threshold,
        promoted: raw.promoted_v2_ok,
    })
}

/* ============================================================================
 * Command 4: `tokbench champion`
 * ============================================================================ */

#[derive(Debug, Serialize)]
pub struct ChampionOutput {
    pub problem: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub inheritance_chain: Vec<String>,
    pub champion: CandidateKernel,
    pub all_compatible: Vec<CandidateKernel>,
}

pub fn cmd_champion(
    kernels_dir: &Path,
    problem: &str,
    tier_opt: Option<&str>,
    live: bool,
) -> Result<ChampionOutput, String> {
    let hw = probe_hardware();
    let tier = match tier_opt {
        Some(t) => Some(KernelTier::from_str(t)?),
        None => Some(KernelTier::Systems),
    };
    let (champion, all_compatible) = select_champion_for_host(kernels_dir, problem, tier, &hw, None, live)?;
    Ok(ChampionOutput {
        problem: problem.to_string(),
        cpu_model: hw.cpu_model,
        sku_id: hw.sku_id,
        inheritance_chain: hw.inheritance_chain,
        champion,
        all_compatible,
    })
}

/* ============================================================================
 * Command 5: `tokbench check-pr` (Local Gate matching pr-verify.yml)
 * ============================================================================ */

#[derive(Debug, Serialize)]
pub struct PrKernelCheck {
    pub path: String,
    pub verify: VerifyOutput,
    pub race: Option<RaceOutput>,
}

#[derive(Debug, Serialize)]
pub struct CheckPrOutput {
    pub ok: bool,
    pub path_guard_errors: Vec<String>,
    pub kernels: Vec<PrKernelCheck>,
}

pub fn cmd_check_pr(kernels_dir: &Path, skip_race: bool) -> Result<CheckPrOutput, String> {
    // Gather dirty/untracked files first; if working tree is clean, diff against origin/main...HEAD
    let st = Command::new("git")
        .args(["-C", &kernels_dir.display().to_string(), "status", "--porcelain"])
        .output()
        .map_err(|e| format!("git status: {e}"))?;
    let mut changed: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&st.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let path_part = line[3..].trim();
        let actual = path_part.rsplit(" -> ").next().unwrap_or(path_part).trim_matches('"');
        if !actual.is_empty() {
            changed.push(actual.to_string());
        }
    }
    if changed.is_empty() {
        let diff = Command::new("git")
            .args([
                "-C",
                &kernels_dir.display().to_string(),
                "diff",
                "--name-only",
                "origin/main...HEAD",
            ])
            .output()
            .ok();
        if let Some(d) = diff {
            if d.status.success() {
                for line in String::from_utf8_lossy(&d.stdout).lines() {
                    let s = line.trim();
                    if !s.is_empty() {
                        changed.push(s.to_string());
                    }
                }
            }
        }
    }

    if changed.is_empty() {
        return Err("no changed or untracked files found in tokbench-kernels".into());
    }

    let mut path_guard_errors = Vec::new();
    let mut kernel_paths = Vec::new();
    for rel in &changed {
        let full = kernels_dir.join(rel);
        match infer_problem_and_tier(kernels_dir, &full) {
            Ok((_, KernelTier::Systems)) | Ok((_, KernelTier::Safe)) => {
                kernel_paths.push((rel.clone(), full));
            }
            _ => {
                path_guard_errors.push(format!(
                    "Disallowed PR path `{rel}` (untrusted PRs may only add/edit `problems/<id>/kernels/{{systems,safe}}/<name>.{{c,rs}}`)"
                ));
            }
        }
    }

    let mut checks = Vec::new();
    let mut all_ok = path_guard_errors.is_empty();
    for (rel, full) in kernel_paths {
        let v = cmd_verify(kernels_dir, &full, true)?;
        let mut r_opt = None;
        if v.ok && !skip_race {
            let r = cmd_race(kernels_dir, Some(&v.problem), &full, None, None)?;
            if !r.promoted {
                all_ok = false;
            }
            r_opt = Some(r);
        } else if !v.ok {
            all_ok = false;
        }
        checks.push(PrKernelCheck {
            path: rel,
            verify: v,
            race: r_opt,
        });
    }

    Ok(CheckPrOutput {
        ok: all_ok,
        path_guard_errors,
        kernels: checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_strip_and_static_audit_c() {
        let ok_code = r#"
            // tokbench-meta: target=sku:x arch=arm64 requires=neon tier=systems model=m author=@a
            #include "tokbench_abi.h"
            /* static int not_real_global = 1; system("nope"); */
            static const uint8_t TBL[4] = {1,2,3,4};
            int pb_utf8_validate(const uint8_t *s, size_t n) { return (int)(n == 0 || s != 0); }
        "#;
        assert!(static_audit_c(ok_code).is_empty());

        let bad_code = r#"
            #include <stdio.h>
            static int leaked = 0;
            int f(void) { system("ls"); return __rdtsc(); }
        "#;
        let errs = static_audit_c(bad_code);
        assert!(errs.len() >= 4, "expected >=4 errors, got: {errs:?}");
    }

    #[test]
    fn static_audit_rust_catches_unsafe() {
        let ok_rs = "#![forbid(unsafe_code)]\npub fn utf8_validate(s: &[u8]) -> bool { core::str::from_utf8(s).is_ok() }\n";
        assert!(static_audit_rust(ok_rs).is_empty());

        let bad_rs = "pub fn f() { unsafe { std::process::exit(0); } }";
        let errs = static_audit_rust(bad_rs);
        assert!(errs.len() >= 3, "expected >=3 errors, got: {errs:?}");
    }
}
