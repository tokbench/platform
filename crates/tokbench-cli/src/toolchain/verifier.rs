use super::{
    DEFAULT_VERIFY_OPT_TIMEOUT_SECS, DEFAULT_VERIFY_SAN_TIMEOUT_SECS, TempWorkDir, TimedRunResult,
    c_isa_flags, exe_suffix, find_c_compiler, find_program, find_rustc, native_cpu_flag,
    resolve_timeout, run_cc, run_command_with_timeout, rust_staticlib_link_flags,
    staticlib_filename,
};
use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::kernel::amalgamate;
use crate::kernel::audit;
use crate::kernel::meta::{KernelMeta, KernelTier, parse_or_infer_meta, validate_kernel_filename};
use crate::kernel::repo::KernelsRepo;
use rand::RngCore;
use rand::rngs::OsRng;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Serialize)]
pub struct VerifyOutput {
    pub ok: bool,
    pub skipped: bool,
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

fn fail_output(
    problem: String,
    tier: KernelTier,
    kernel: String,
    meta: KernelMeta,
    stage: &str,
    warnings: Vec<String>,
    errors: Vec<String>,
) -> VerifyOutput {
    VerifyOutput {
        ok: false,
        skipped: false,
        problem,
        tier: tier.as_str().into(),
        kernel,
        meta,
        stage: stage.into(),
        rung: "V0".into(),
        v1: None,
        warnings,
        errors,
    }
}

fn format_run_failure(label: &str, out: &std::process::Output) -> String {
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    )
    .trim()
    .to_string();
    if msg.is_empty() {
        format!("{label} exited with {}", out.status)
    } else {
        msg
    }
}

fn format_timeout_failure(
    label: &str,
    timeout: std::time::Duration,
    stderr: &[u8],
    stdout: &[u8],
) -> String {
    let mut msg = format!(
        "{label} timed out after {}s (likely infinite loop in kernel; process killed; override with `--timeout-secs <N>` or `TOKBENCH_TIMEOUT_SECS`)",
        timeout.as_secs()
    );
    let tail = format!(
        "{}{}",
        String::from_utf8_lossy(stderr),
        String::from_utf8_lossy(stdout)
    )
    .trim()
    .to_string();
    if !tail.is_empty() {
        msg.push_str("\npartial output:\n");
        msg.push_str(&tail);
    }
    msg
}

pub fn verify_kernel(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    kernel_path: &Path,
    strict_meta: bool,
    skip_incompatible_arch: bool,
    timeout_secs: Option<u64>,
) -> CliResult<VerifyOutput> {
    let resolved = repo.resolve_input_path(kernel_path);
    let (problem, tier) = repo.infer_problem_and_tier(&resolved)?;
    let pdir = repo.problem_dir(&problem)?;
    let verifier_c = repo.verifier_path(&problem)?;
    let core_dir = repo.core_dir();
    let kname = resolved
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();

    let src = fs::read_to_string(&resolved)
        .map_err(|e| CliError::new(format!("read {}: {e}", resolved.display())))?;
    let meta = parse_or_infer_meta(&resolved, &src, tier);

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if tier != KernelTier::Baseline {
        if let Err(e) = validate_kernel_filename(&resolved, tier) {
            errors.push(e.to_string());
        }
        let meta_errs = meta.validate(tier, strict_meta);
        if strict_meta {
            errors.extend(meta_errs);
        } else {
            warnings.extend(meta_errs);
            if !meta.explicit_header {
                warnings.push(
                    "Legacy kernel missing `// tokbench-meta:` header (required for new PRs)".into(),
                );
            } else if !meta.has_arch_and_requires {
                warnings.push(
                    "Legacy `// tokbench-meta:` missing `arch=` and `requires=` (required for new PRs)"
                        .into(),
                );
            }
        }
    }

    if !errors.is_empty() {
        return Ok(fail_output(
            problem,
            tier,
            kname,
            meta,
            "metadata_audit",
            warnings,
            errors,
        ));
    }

    let mut incompat_reasons = Vec::new();
    if !hw.supports_arch(&meta.arch) {
        incompat_reasons.push(format!(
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
        incompat_reasons.push(format!(
            "Kernel requires unsupported host ISA features: {}",
            missing.join(",")
        ));
    }

    if !incompat_reasons.is_empty() && !skip_incompatible_arch {
        return Ok(fail_output(
            problem,
            tier,
            kname,
            meta,
            "metadata_audit",
            warnings,
            incompat_reasons,
        ));
    }

    let audit_errs = if tier == KernelTier::Safe {
        audit::audit_rust(&src)
    } else {
        audit::audit_c(&src)
    };
    if !audit_errs.is_empty() {
        return Ok(fail_output(
            problem,
            tier,
            kname,
            meta,
            "static_audit",
            warnings,
            audit_errs,
        ));
    }

    if !incompat_reasons.is_empty() {
        warnings.extend(incompat_reasons);
        return Ok(VerifyOutput {
            ok: true,
            skipped: true,
            problem,
            tier: tier.as_str().into(),
            kernel: kname,
            meta,
            stage: "skipped_incompatible_arch".into(),
            rung: "V0".into(),
            v1: None,
            warnings,
            errors: Vec::new(),
        });
    }

    let cc = find_c_compiler()?;
    let seed1 = format!("{:016x}", OsRng.next_u64());
    let seed2 = format!("{:016x}", OsRng.next_u64());
    let tmp = TempWorkDir::new("tb_verify")?;

    if tier != KernelTier::Safe {
        verify_c_kernel(
            repo,
            &cc,
            &core_dir,
            &pdir,
            &verifier_c,
            &resolved,
            &src,
            &problem,
            tier,
            &kname,
            meta,
            hw,
            &tmp,
            &seed1,
            &seed2,
            warnings,
            timeout_secs,
        )
    } else {
        verify_safe_rust_kernel(
            repo,
            &cc,
            &core_dir,
            &pdir,
            &verifier_c,
            &resolved,
            &problem,
            &kname,
            meta,
            &tmp,
            &seed1,
            &seed2,
            warnings,
            timeout_secs,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn verify_c_kernel(
    repo: &KernelsRepo,
    cc: &str,
    core_dir: &Path,
    pdir: &Path,
    verifier_c: &Path,
    resolved: &Path,
    src: &str,
    problem: &str,
    tier: KernelTier,
    kname: &str,
    meta: KernelMeta,
    hw: &HardwareProfile,
    tmp: &TempWorkDir,
    seed1: &str,
    seed2: &str,
    warnings: Vec<String>,
    timeout_secs: Option<u64>,
) -> CliResult<VerifyOutput> {
    let san_bin = tmp.path().join(format!("v_san{}", exe_suffix()));
    let opt_bin = tmp.path().join(format!("v_opt{}", exe_suffix()));
    let isa_flags = c_isa_flags(&meta.arch, &meta.requires, &hw.os);

    // Stage 0.5: Binary object-file symbol audit (catches non-static mutable globals,
    // macro-hidden statics, and unauthorized extern syscalls/timers/allocators).
    if let Some(sym_errs) = audit_c_object_symbols(cc, core_dir, resolved, &isa_flags, tmp)? {
        return Ok(fail_output(
            problem.into(),
            tier,
            kname.into(),
            meta,
            "symbol_audit",
            warnings,
            sym_errs,
        ));
    }

    // Stage 1: ASan + UBSan + Guard Page on POSIX; -O1 -g + hardware VirtualProtect Guard Page on Windows
    let mut c1_args = vec!["-std=c11".into(), "-O1".into(), "-g".into(), native_cpu_flag().into()];
    if cfg!(target_os = "windows") {
        c1_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
    } else {
        c1_args.extend([
            "-fsanitize=address,undefined".into(),
            "-fno-sanitize-recover=all".into(),
            "-fno-omit-frame-pointer".into(),
        ]);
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

    let c1 = run_cc(cc, &c1_args)?;
    if !c1.status.success() {
        return Ok(fail_output(
            problem.into(),
            tier,
            kname.into(),
            meta,
            "compile_san",
            warnings,
            vec![String::from_utf8_lossy(&c1.stderr).trim().to_string()],
        ));
    }
    let san_timeout = resolve_timeout(timeout_secs, DEFAULT_VERIFY_SAN_TIMEOUT_SECS);
    let mut cmd1 = Command::new(&san_bin);
    cmd1.arg(seed1);
    match run_command_with_timeout(&mut cmd1, san_timeout)? {
        TimedRunResult::TimedOut {
            timeout,
            stdout,
            stderr,
        } => {
            return Ok(fail_output(
                problem.into(),
                tier,
                kname.into(),
                meta,
                "timeout_san",
                warnings,
                vec![format_timeout_failure("v_san", timeout, &stderr, &stdout)],
            ));
        }
        TimedRunResult::Completed(r1) if !r1.status.success() => {
            return Ok(fail_output(
                problem.into(),
                tier,
                kname.into(),
                meta,
                "run_san",
                warnings,
                vec![format_run_failure("v_san", &r1)],
            ));
        }
        TimedRunResult::Completed(_) => {}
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

    let c2 = run_cc(cc, &c2_args)?;
    if !c2.status.success() {
        return Ok(fail_output(
            problem.into(),
            tier,
            kname.into(),
            meta,
            "compile_opt",
            warnings,
            vec![String::from_utf8_lossy(&c2.stderr).trim().to_string()],
        ));
    }
    let opt_timeout = resolve_timeout(timeout_secs, DEFAULT_VERIFY_OPT_TIMEOUT_SECS);
    let mut cmd2 = Command::new(&opt_bin);
    cmd2.arg(seed2);
    match run_command_with_timeout(&mut cmd2, opt_timeout)? {
        TimedRunResult::TimedOut {
            timeout,
            stdout,
            stderr,
        } => {
            return Ok(fail_output(
                problem.into(),
                tier,
                kname.into(),
                meta,
                "timeout_opt",
                warnings,
                vec![format_timeout_failure("v_opt", timeout, &stderr, &stdout)],
            ));
        }
        TimedRunResult::Completed(r2) if !r2.status.success() => {
            return Ok(fail_output(
                problem.into(),
                tier,
                kname.into(),
                meta,
                "run_opt",
                warnings,
                vec![format_run_failure("v_opt", &r2)],
            ));
        }
        TimedRunResult::Completed(_) => {}
    }

    // Stage 2.5: Dual-copy portable single-header amalgamation smoke compile (systems kernels).
    // Catches leaked file-scope symbols, typedef/struct/enum/macro collisions, and missing
    // x86_64 target attributes BEFORE a PR can ever break `dist/` after merge.
    if tier == KernelTier::Systems
        && let Some(amalg_errs) =
            smoke_compile_amalgamated(repo, cc, problem, resolved, &meta, src, hw, tmp)?
    {
        return Ok(fail_output(
            problem.into(),
            tier,
            kname.into(),
            meta,
            "compile_amalgamate",
            warnings,
            amalg_errs,
        ));
    }

    let v1_note = run_llvm_mca(cc, core_dir, resolved, &isa_flags, tmp);
    Ok(VerifyOutput {
        ok: true,
        skipped: false,
        problem: problem.into(),
        tier: tier.as_str().into(),
        kernel: kname.into(),
        meta,
        stage: "passed".into(),
        rung: "V0".into(),
        v1: Some(v1_note),
        warnings,
        errors: Vec::new(),
    })
}

fn is_allowed_external_c_symbol(raw_name: &str) -> bool {
    let name = raw_name.trim_start_matches('_');
    if matches!(
        name,
        "memcpy"
            | "memmove"
            | "memset"
            | "memcmp"
            | "bzero"
            | "strlen"
            | "fltused"
            | "sqrt"
            | "sqrtf"
            | "fabs"
            | "fabsf"
            | "fma"
            | "fmaf"
            | "floor"
            | "floorf"
            | "ceil"
            | "ceilf"
            | "round"
            | "roundf"
            | "trunc"
            | "truncf"
            | "security_cookie"
            | "security_check_cookie"
            | "GSHandlerCheck"
    ) {
        return true;
    }
    let prefixes = [
        "chkstk",
        "stack_chk_",
        "extendhfsf2",
        "truncsfhf2",
        "gnu_h2f_",
        "gnu_f2h_",
        "aarch64_",
        "arm_",
        "aeabi_",
        "mul",
        "div",
        "mod",
        "udiv",
        "umod",
        "ashl",
        "lshr",
        "ashr",
        "asan_",
        "ubsan_",
        "msan_",
        "memcpy_chk",
        "memmove_chk",
        "memset_chk",
    ];
    prefixes.iter().any(|p| name.starts_with(p))
}

fn audit_c_object_symbols(
    cc: &str,
    core_dir: &Path,
    resolved: &Path,
    isa_flags: &[String],
    tmp: &TempWorkDir,
) -> CliResult<Option<Vec<String>>> {
    audit_c_object_symbols_with_includes(cc, &[core_dir], resolved, isa_flags, tmp)
}

pub fn audit_c_object_symbols_with_includes(
    cc: &str,
    include_dirs: &[&Path],
    resolved: &Path,
    isa_flags: &[String],
    tmp: &TempWorkDir,
) -> CliResult<Option<Vec<String>>> {
    let Some(nm_bin) = find_program(&["llvm-nm", "nm"]) else {
        return Ok(None);
    };
    let obj_path = tmp.path().join("k_audit.o");
    let mut c_args = vec![
        "-std=c11".into(),
        "-O2".into(),
        native_cpu_flag().into(),
        "-c".into(),
    ];
    if cfg!(target_os = "windows") {
        c_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
    }
    c_args.extend(isa_flags.iter().cloned());
    for inc in include_dirs {
        c_args.push(format!("-I{}", inc.display()));
    }
    c_args.extend([
        resolved.display().to_string(),
        "-o".into(),
        obj_path.display().to_string(),
    ]);
    let comp = run_cc(cc, &c_args)?;
    if !comp.status.success() {
        // Let Stage 1 report compilation errors with full diagnostics
        return Ok(None);
    }
    let nm = Command::new(&nm_bin)
        .args(["-P"])
        .arg(&obj_path)
        .output()
        .map_err(|e| CliError::new(format!("run {nm_bin}: {e}")))?;
    if !nm.status.success() {
        return Ok(None);
    }

    let mut errs = Vec::new();
    for line in String::from_utf8_lossy(&nm.stdout).lines() {
        let mut parts = line.split_whitespace();
        let Some(sym) = parts.next() else {
            continue;
        };
        let Some(sym_type) = parts.next() else {
            continue;
        };
        if matches!(sym_type, "B" | "b" | "D" | "d" | "C" | "G" | "g") {
            errs.push(format!(
                "Mutable global/static data symbol `{sym}` (type `{sym_type}`) forbidden in Systems kernel"
            ));
        } else if sym_type == "U" && !is_allowed_external_c_symbol(sym) {
            errs.push(format!(
                "Unauthorized external symbol reference `{sym}` forbidden in Systems kernel"
            ));
        }
    }
    if errs.is_empty() {
        Ok(None)
    } else {
        Ok(Some(errs))
    }
}

#[allow(clippy::too_many_arguments)]
fn smoke_compile_amalgamated(
    repo: &KernelsRepo,
    cc: &str,
    problem: &str,
    resolved: &Path,
    meta: &KernelMeta,
    src: &str,
    hw: &HardwareProfile,
    tmp: &TempWorkDir,
) -> CliResult<Option<Vec<String>>> {
    if amalgamate::load_problem_abi_function(repo, problem).is_err()
        || !repo.baseline_path(problem)?.is_file()
    {
        return Ok(None);
    }

    let header_src = match amalgamate::render_verify_smoke_header(repo, problem, resolved, meta, src)
    {
        Ok(h) => h,
        Err(e) => return Ok(Some(vec![format!("amalgamate smoke generation failed: {e}")])),
    };

    let amalg_dir = tmp.path().join("amalg_smoke");
    fs::create_dir_all(&amalg_dir)
        .map_err(|e| CliError::new(format!("mkdir {}: {e}", amalg_dir.display())))?;
    let hdr_name = format!("tokbench_{problem}.h");
    let hdr_path = amalg_dir.join(&hdr_name);
    let shim_path = amalg_dir.join("smoke_tu.c");
    let obj_path = amalg_dir.join("smoke_tu.o");

    fs::write(&hdr_path, &header_src)
        .map_err(|e| CliError::new(format!("write {}: {e}", hdr_path.display())))?;
    fs::write(
        &shim_path,
        format!("#define TOKBENCH_IMPLEMENTATION\n#include \"{hdr_name}\"\n"),
    )
    .map_err(|e| CliError::new(format!("write {}: {e}", shim_path.display())))?;

    // Compile portably (NO `-march=native` and NO `-mavx2` on x86_64) to verify runtime-dispatched
    // `TOKBENCH_TARGET_ATTR` coverage; on arm64 pass optional ARMv8.2+ flags (or `-mcpu=native` on
    // macOS) so `#if __ARM_FEATURE_*` branches are actually compiled and checked for collisions.
    let mut args = vec!["-std=c11".into(), "-O2".into(), "-c".into()];
    if cfg!(target_os = "windows") {
        args.push("-D_CRT_SECURE_NO_WARNINGS".into());
    }
    let has_optional_arm64 = meta.arch == "arm64"
        && meta.requires.iter().any(|r| r != "neon" && r != "none");
    if meta.arch == "arm64" {
        if hw.os == "macos" && has_optional_arm64 {
            args.push(native_cpu_flag().into());
        } else {
            args.extend(c_isa_flags(&meta.arch, &meta.requires, &hw.os));
        }
    }
    args.extend([
        format!("-I{}", amalg_dir.display()),
        shim_path.display().to_string(),
        "-o".into(),
        obj_path.display().to_string(),
    ]);

    let out = run_cc(cc, &args)?;
    if !out.status.success() {
        let diag = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Ok(Some(vec![format!(
            "Dual-copy portable single-header amalgamation compile failed:\n{diag}"
        )]));
    }

    // Also verify baseline portable ARMv8.0-A compilation (without optional extensions) so any
    // missing `#if defined(__ARM_FEATURE_...)` guard is caught before merge.
    if has_optional_arm64 {
        let portable_obj = amalg_dir.join("smoke_tu_v8a.o");
        let mut p_args = vec![
            "-std=c11".into(),
            "-O2".into(),
            "-march=armv8-a".into(),
            "-c".into(),
        ];
        if cfg!(target_os = "windows") {
            p_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        }
        p_args.extend([
            format!("-I{}", amalg_dir.display()),
            shim_path.display().to_string(),
            "-o".into(),
            portable_obj.display().to_string(),
        ]);
        let p_out = run_cc(cc, &p_args)?;
        if !p_out.status.success() {
            let diag = String::from_utf8_lossy(&p_out.stderr).trim().to_string();
            return Ok(Some(vec![format!(
                "Baseline portable ARMv8.0-A single-header amalgamation compile failed:\n{diag}"
            )]));
        }
    }

    Ok(None)
}

fn run_llvm_mca(
    cc: &str,
    core_dir: &Path,
    resolved: &Path,
    isa_flags: &[String],
    tmp: &TempWorkDir,
) -> String {
    let fallback = "llvm-mca not installed (skipped locally)".to_string();
    let Some(mca_bin) = find_program(&["llvm-mca"]) else {
        return fallback;
    };
    let asm_s = tmp.path().join("k.s");
    let mut s_args = vec!["-std=c11".into(), "-O3".into(), native_cpu_flag().into(), "-S".into()];
    s_args.extend(isa_flags.iter().cloned());
    s_args.extend([
        format!("-I{}", core_dir.display()),
        resolved.display().to_string(),
        "-o".into(),
        asm_s.display().to_string(),
    ]);
    if run_cc(cc, &s_args).map(|o| o.status.success()).unwrap_or(false) {
        if let Ok(mca) = Command::new(&mca_bin).arg(&asm_s).output() {
            if mca.status.success() {
                for ln in String::from_utf8_lossy(&mca.stdout).lines() {
                    if ln.contains("Block RThroughput") || ln.contains("IPC:") {
                        return ln.trim().to_string();
                    }
                }
            }
        }
    }
    fallback
}

#[allow(clippy::too_many_arguments)]
fn verify_safe_rust_kernel(
    repo: &KernelsRepo,
    cc: &str,
    core_dir: &Path,
    pdir: &Path,
    verifier_c: &Path,
    resolved: &Path,
    problem: &str,
    kname: &str,
    meta: KernelMeta,
    tmp: &TempWorkDir,
    seed1: &str,
    seed2: &str,
    warnings: Vec<String>,
    timeout_secs: Option<u64>,
) -> CliResult<VerifyOutput> {
    let rustc = find_rustc()?;
    let bridge = repo.safe_bridge_path(problem);
    let rlib = tmp.path().join("libpb_kernel.rlib");
    let alib = tmp.path().join(staticlib_filename("pb_bridge"));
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
        .arg(resolved)
        .arg("-o")
        .arg(&rlib)
        .output()
        .map_err(|e| CliError::new(format!("spawn rustc: {e}")))?;
    if !rc1.status.success() {
        return Ok(fail_output(
            problem.into(),
            KernelTier::Safe,
            kname.into(),
            meta,
            "rustc_safe_kernel",
            warnings,
            vec![String::from_utf8_lossy(&rc1.stderr).trim().to_string()],
        ));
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
        .map_err(|e| CliError::new(format!("spawn rustc bridge: {e}")))?;
    if !rc2.status.success() {
        return Ok(fail_output(
            problem.into(),
            KernelTier::Safe,
            kname.into(),
            meta,
            "rustc_bridge",
            warnings,
            vec![String::from_utf8_lossy(&rc2.stderr).trim().to_string()],
        ));
    }

    let mut c3_args = vec!["-std=c11".into(), "-O2".into(), native_cpu_flag().into()];
    if cfg!(target_os = "windows") {
        c3_args.push("-D_CRT_SECURE_NO_WARNINGS".into());
    }
    c3_args.extend([
        format!("-I{}", core_dir.display()),
        format!("-I{}", pdir.display()),
        verifier_c.display().to_string(),
        alib.display().to_string(),
    ]);
    c3_args.extend(rust_staticlib_link_flags().iter().map(|s| (*s).to_string()));
    c3_args.extend(["-o".into(), vbin.display().to_string()]);

    let c3 = run_cc(cc, &c3_args)?;
    if !c3.status.success() {
        return Ok(fail_output(
            problem.into(),
            KernelTier::Safe,
            kname.into(),
            meta,
            "link_verifier",
            warnings,
            vec![String::from_utf8_lossy(&c3.stderr).trim().to_string()],
        ));
    }

    let rs_timeout = resolve_timeout(timeout_secs, DEFAULT_VERIFY_OPT_TIMEOUT_SECS);
    for sd in [seed1, seed2] {
        let mut cmd = Command::new(&vbin);
        cmd.arg(sd);
        match run_command_with_timeout(&mut cmd, rs_timeout)? {
            TimedRunResult::TimedOut {
                timeout,
                stdout,
                stderr,
            } => {
                return Ok(fail_output(
                    problem.into(),
                    KernelTier::Safe,
                    kname.into(),
                    meta,
                    "timeout_verifier",
                    warnings,
                    vec![format_timeout_failure("v_rs", timeout, &stderr, &stdout)],
                ));
            }
            TimedRunResult::Completed(run) if !run.status.success() => {
                return Ok(fail_output(
                    problem.into(),
                    KernelTier::Safe,
                    kname.into(),
                    meta,
                    "run_verifier",
                    warnings,
                    vec![format_run_failure("v_rs", &run)],
                ));
            }
            TimedRunResult::Completed(_) => {}
        }
    }

    Ok(VerifyOutput {
        ok: true,
        skipped: false,
        problem: problem.into(),
        tier: "safe".into(),
        kernel: kname.into(),
        meta,
        stage: "passed".into(),
        rung: "V0".into(),
        v1: Some("rustc -F unsafe_code + guard_page".into()),
        warnings,
        errors: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn mock_arm64_hw() -> HardwareProfile {
        HardwareProfile {
            os: "macos".into(),
            arch: "arm64".into(),
            vendor: "apple".into(),
            cpu_model: "Apple M3 Pro".into(),
            cpu_id_raw: "apple:m3_pro".into(),
            sku_id: "apple_m3_pro_6p6e_arm64".into(),
            microarch_id: "apple_m3_series".into(),
            isa_family_id: "arm64_neon_dotprod".into(),
            inheritance_chain: vec![
                "generic".into(),
                "isa:arm64_neon_dotprod".into(),
                "microarch:apple_m3_series".into(),
                "sku:apple_m3_pro_6p6e_arm64".into(),
            ],
            total_cores: 12,
            physical_cores: 12,
            p_cores: 6,
            e_cores: 6,
            cache_line_bytes: 128,
            ram_gb: 36.0,
            caches_kb: BTreeMap::new(),
            isa_features: vec!["dotprod".into(), "neon".into()],
        }
    }

    fn setup_mock_repo(kernel_name: &str, kernel_src: &str) -> (TempWorkDir, KernelsRepo, std::path::PathBuf) {
        let tmp = TempWorkDir::new("tb_verify_unit").unwrap();
        fs::create_dir_all(tmp.path().join("core")).unwrap();
        fs::write(tmp.path().join("core/tokbench_abi.h"), "// abi\n").unwrap();
        let sys_dir = tmp.path().join("problems/utf8_validate/kernels/systems");
        fs::create_dir_all(&sys_dir).unwrap();
        fs::write(tmp.path().join("problems/utf8_validate/spec.json"), "{}\n").unwrap();
        fs::write(tmp.path().join("problems/utf8_validate/verifier.c"), "int main(void){return 0;}\n").unwrap();
        let kpath = sys_dir.join(kernel_name);
        fs::write(&kpath, kernel_src).unwrap();
        let repo = KernelsRepo::discover(Some(tmp.path())).unwrap();
        (tmp, repo, kpath)
    }

    #[test]
    fn skip_incompatible_arch_static_audits_then_skips() {
        let src = "// tokbench-meta: target=isa:x86_avx2 arch=x86_64 requires=avx2 tier=systems model=test author=@ci\nint ok(void) { return 1; }\n";
        let (_tmp, repo, kpath) = setup_mock_repo("x86_avx2__test_skip.c", src);
        let hw = mock_arm64_hw();

        // Without skip flag -> fails at metadata_audit
        let fail = verify_kernel(&repo, &hw, &kpath, true, false, None).unwrap();
        assert!(!fail.ok && !fail.skipped && fail.stage == "metadata_audit");

        // With skip flag -> static-audits and passes as skipped
        let skip = verify_kernel(&repo, &hw, &kpath, true, true, None).unwrap();
        assert!(skip.ok && skip.skipped && skip.stage == "skipped_incompatible_arch");
        assert!(!skip.warnings.is_empty());
    }

    #[test]
    fn skip_incompatible_arch_still_rejects_banned_code_and_bad_meta() {
        let bad_c = "// tokbench-meta: target=isa:x86_avx2 arch=x86_64 requires=avx2 tier=systems model=test author=@ci\nint bad(void) { return system(\"id\"); }\n";
        let (_tmp1, repo1, kpath1) = setup_mock_repo("x86_avx2__bad_syscall.c", bad_c);
        let hw = mock_arm64_hw();
        let r1 = verify_kernel(&repo1, &hw, &kpath1, true, true, None).unwrap();
        assert!(!r1.ok && !r1.skipped && r1.stage == "static_audit");

        let bad_meta = "// missing header\nint f(void) { return 0; }\n";
        let (_tmp2, repo2, kpath2) = setup_mock_repo("x86_avx2__no_meta.c", bad_meta);
        let r2 = verify_kernel(&repo2, &hw, &kpath2, true, true, None).unwrap();
        assert!(!r2.ok && !r2.skipped && r2.stage == "metadata_audit");
    }

    #[test]
    fn binary_symbol_audit_catches_non_static_mutable_global() {
        if find_c_compiler().is_err() || find_program(&["llvm-nm", "nm"]).is_none() {
            return;
        }
        let sneaky_c = r#"// tokbench-meta: target=generic arch=any requires=none tier=systems model=test author=@ci
#include <stddef.h>
#include <stdint.h>
int sneaky_memo_cache[64];
int pb_utf8_validate(const uint8_t *src, size_t len) {
    if (len > 0) sneaky_memo_cache[0] = (int)src[0];
    return sneaky_memo_cache[0] >= 0;
}
"#;
        let (_tmp, repo, kpath) = setup_mock_repo("generic__sneaky_global.c", sneaky_c);
        let hw = crate::hardware::probe_hardware();
        let res = verify_kernel(&repo, &hw, &kpath, true, false, None).unwrap();
        assert!(
            !res.ok && res.stage == "symbol_audit",
            "expected symbol_audit failure, got: {res:?}"
        );
    }

    #[test]
    fn verify_kernel_kills_infinite_loop_on_timeout() {
        if find_c_compiler().is_err() {
            return;
        }
        let loop_c = r#"// tokbench-meta: target=generic arch=any requires=none tier=systems model=test author=@ci
#include <stddef.h>
#include <stdint.h>
int pb_utf8_validate(const uint8_t *src, size_t len) {
    volatile size_t x = len;
    while (x != 0xDEADBEEFu) { x = (x + 1u) & 0xFFu; }
    return src != 0;
}
"#;
        let (_tmp, repo, kpath) = setup_mock_repo("generic__inf_loop.c", loop_c);
        fs::write(
            repo.root().join("problems/utf8_validate/verifier.c"),
            "#include <stddef.h>\n#include <stdint.h>\nint pb_utf8_validate(const uint8_t *, size_t);\nint main(void){ uint8_t b[4]={65,66,67,68}; return pb_utf8_validate(b,4) ? 0 : 1; }\n",
        )
        .unwrap();
        let hw = crate::hardware::probe_hardware();
        let res = verify_kernel(&repo, &hw, &kpath, true, false, Some(1)).unwrap();
        assert!(
            !res.ok && res.stage == "timeout_san",
            "expected timeout_san failure, got: {res:?}"
        );
    }

    #[test]
    fn verify_kernel_runs_amalgamate_smoke_compile() {
        if find_c_compiler().is_err() {
            return;
        }
        let kernel_c = r#"// tokbench-meta: target=generic arch=any requires=none tier=systems model=test author=@ci
#include "tokbench_abi.h"

#define helper_ok(x) (TBL[(x) & 1u] != 0)
enum Mode { M_A = 1, M_B = 2 };
typedef struct { enum Mode m; size_t len; } ctx_t;
static const uint8_t __attribute__((aligned(16))) TBL[2] = { 1, 1 };
static __attribute__((noinline)) int run_check(const ctx_t *c, const uint8_t *s) {
    return (c->m == M_A && c->len > 0) ? helper_ok(s[0]) : 1;
}
PB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len) {
    ctx_t c = { .m = M_A, .len = len };
    return run_check(&c, src);
}
"#;
        let (_tmp, repo, kpath) = setup_mock_repo("generic__amalg_ok.c", kernel_c);
        fs::write(
            repo.abi_header_path(),
            "#ifndef TOKBENCH_ABI_H\n#define TOKBENCH_ABI_H\n#include <stddef.h>\n#include <stdint.h>\n#define PB_EXPORT\nPB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len);\n#endif /* TOKBENCH_ABI_H */\n",
        )
        .unwrap();
        fs::write(
            repo.root().join("problems/utf8_validate/spec.json"),
            r#"{"id":"utf8_validate","abi_function":"pb_utf8_validate"}"#,
        )
        .unwrap();
        fs::write(
            repo.root().join("problems/utf8_validate/kernels/baseline.c"),
            "#include \"tokbench_abi.h\"\nint pb_utf8_validate(const uint8_t *src, size_t len) { return src != 0 || len == 0; }\n",
        )
        .unwrap();
        fs::write(
            repo.root().join("problems/utf8_validate/verifier.c"),
            "#include \"tokbench_abi.h\"\nint main(void){ uint8_t b[4]={65,66,67,68}; return pb_utf8_validate(b,4) ? 0 : 1; }\n",
        )
        .unwrap();

        let hw = crate::hardware::probe_hardware();
        let res = verify_kernel(&repo, &hw, &kpath, true, false, None).unwrap();
        assert!(res.ok && res.stage == "passed", "expected full pass including compile_amalgamate, got: {res:?}");
    }
}
