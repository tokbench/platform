pub mod ablation;
mod ablation_templates;
pub mod racer;
pub mod verifier;

use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::kernel::meta::{KernelMeta, KernelTier};
use crate::kernel::repo::KernelsRepo;
use rand::RngCore;
use rand::rngs::OsRng;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_VERIFY_SAN_TIMEOUT_SECS: u64 = 60;
pub const DEFAULT_VERIFY_OPT_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_RACE_TIMEOUT_SECS: u64 = 120;

/// Resolves an execution timeout from CLI `--timeout-secs`, fallback env `TOKBENCH_TIMEOUT_SECS`,
/// or a command-specific default. Passing `0` disables the timeout (`None`).
pub fn resolve_timeout(override_secs: Option<u64>, default_secs: u64) -> Option<Duration> {
    let secs = override_secs
        .or_else(|| {
            std::env::var("TOKBENCH_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
        })
        .unwrap_or(default_secs);
    if secs == 0 {
        None
    } else {
        Some(Duration::from_secs(secs))
    }
}

pub enum TimedRunResult {
    Completed(Output),
    TimedOut {
        timeout: Duration,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
}

/// Spawns `cmd` with piped stdout/stderr drained on background threads and kills the child
/// cleanly if it exceeds `timeout`.
pub fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Option<Duration>,
) -> CliResult<TimedRunResult> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| CliError::new(format!("failed to spawn child process: {e}")))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let status_opt = match timeout {
        None => Some(
            child
                .wait()
                .map_err(|e| CliError::new(format!("wait child process failed: {e}")))?,
        ),
        Some(limit) => {
            let start = Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => {
                        if start.elapsed() >= limit {
                            let _ = child.kill();
                            let _ = child.wait();
                            break None;
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(e) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(CliError::new(format!("poll child process failed: {e}")));
                    }
                }
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    match status_opt {
        Some(status) => Ok(TimedRunResult::Completed(Output {
            status,
            stdout,
            stderr,
        })),
        None => Ok(TimedRunResult::TimedOut {
            timeout: timeout.unwrap_or_default(),
            stdout,
            stderr,
        }),
    }
}

/// RAII temporary working directory cleaned up automatically on drop.
pub struct TempWorkDir(PathBuf);

impl TempWorkDir {
    pub fn new(prefix: &str) -> CliResult<Self> {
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
        fs::create_dir_all(&dir)
            .map_err(|e| CliError::new(format!("mkdir temp {}: {e}", dir.display())))?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn shared_lib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    }
}

pub fn exe_suffix() -> &'static str {
    if cfg!(target_os = "windows") { ".exe" } else { "" }
}

pub fn native_cpu_flag() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "-march=native"
    } else {
        "-mcpu=native"
    }
}

pub fn staticlib_filename(name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{name}.lib")
    } else {
        format!("lib{name}.a")
    }
}

pub fn rust_staticlib_link_flags() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &[
            "-lsynchronization",
            "-lws2_32",
            "-luserenv",
            "-lbcrypt",
            "-lntdll",
            "-ladvapi32",
            "-lkernel32",
        ]
    } else {
        &["-lm", "-lpthread", "-ldl"]
    }
}

pub fn find_program(candidates: &[&str]) -> Option<String> {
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

pub fn find_c_compiler() -> CliResult<String> {
    find_program(&["clang", "gcc"]).ok_or_else(|| CliError::new("clang or gcc not found in PATH"))
}

pub fn find_rustc() -> CliResult<String> {
    find_program(&["rustc"]).ok_or_else(|| CliError::new("rustc not found in PATH"))
}

pub fn run_cc(cc: &str, args: &[String]) -> CliResult<Output> {
    let out = Command::new(cc)
        .args(args)
        .output()
        .map_err(|e| CliError::new(format!("failed to spawn `{cc}`: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if args.iter().any(|a| a == "-mcpu=native")
            && (stderr.contains("-mcpu=") || stderr.contains("-mcpu=native"))
        {
            let fallback: Vec<String> = args
                .iter()
                .map(|a| if a == "-mcpu=native" { "-march=native".into() } else { a.clone() })
                .collect();
            return Command::new(cc)
                .args(&fallback)
                .output()
                .map_err(|e| CliError::new(format!("failed to spawn `{cc}`: {e}")));
        }
    }
    Ok(out)
}

/// Maps canonical `requires` ISA features to compiler target flags for clang/gcc.
pub fn c_isa_flags(arch: &str, requires: &[String], os: &str) -> Vec<String> {
    let mut flags = Vec::new();
    if arch == "x86_64" {
        for r in requires {
            let f = match r.as_str() {
                "sse4_2" => Some("-msse4.2"),
                "popcnt" => Some("-mpopcnt"),
                "aes" => Some("-maes"),
                "pclmulqdq" => Some("-mpclmul"),
                "sha" => Some("-msha"),
                "avx" => Some("-mavx"),
                "avx2" => Some("-mavx2"),
                "fma" => Some("-mfma"),
                "bmi1" => Some("-mbmi"),
                "bmi2" => Some("-mbmi2"),
                "avx_vnni" => Some("-mavxvnni"),
                "avx512f" => Some("-mavx512f"),
                "avx512bw" => Some("-mavx512bw"),
                "avx512cd" => Some("-mavx512cd"),
                "avx512dq" => Some("-mavx512dq"),
                "avx512vl" => Some("-mavx512vl"),
                "avx512vnni" => Some("-mavx512vnni"),
                "avx512vbmi" => Some("-mavx512vbmi"),
                "avx512vbmi2" => Some("-mavx512vbmi2"),
                "avx512vpopcntdq" => Some("-mavx512vpopcntdq"),
                "avx512bf16" => Some("-mavx512bf16"),
                _ => None,
            };
            if let Some(flag) = f {
                flags.push(flag.to_string());
            }
        }
    } else if arch == "arm64" {
        let mut exts = Vec::new();
        for r in requires {
            match r.as_str() {
                "fp16" => exts.push("fp16"),
                "dotprod" => exts.push("dotprod"),
                "i8mm" => exts.push("i8mm"),
                "bf16" => exts.push("bf16"),
                "sve" => exts.push("sve"),
                "sve2" => exts.push("sve2"),
                "sme" => exts.push("sme"),
                "sme2" => exts.push("sme2"),
                "crc32" => exts.push("crc"),
                "aes" | "pmull" => exts.push("crypto"),
                "sha2" => exts.push("sha2"),
                "sha3" | "sha512" => exts.push("sha3"),
                "lse" => exts.push("lse"),
                "rcpc" => exts.push("rcpc"),
                _ => {}
            }
        }
        exts.sort();
        exts.dedup();
        if !exts.is_empty() {
            if os == "macos" {
                flags.push(format!("-mcpu=native+{}", exts.join("+")));
            } else {
                flags.push(format!("-march=armv8.2-a+{}", exts.join("+")));
            }
        }
    }
    flags
}

/// Compiles a C11 Systems or Safe Rust kernel into a loadable shared library (`.dylib`/`.so`/`.dll`).
pub fn build_shared_lib(
    repo: &KernelsRepo,
    problem: &str,
    tier: KernelTier,
    meta: &KernelMeta,
    hw: &HardwareProfile,
    kernel_path: &Path,
    out_lib: &Path,
) -> CliResult<()> {
    if tier == KernelTier::Safe {
        let rustc = find_rustc()?;
        let bridge = repo.safe_bridge_path(problem);
        if !bridge.is_file() {
            return Err(CliError::new(format!(
                "missing Safe Rust FFI bridge: {}",
                bridge.display()
            )));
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
            .map_err(|e| CliError::new(format!("spawn rustc: {e}")))?;
        if !r1.status.success() {
            return Err(CliError::new(format!(
                "rustc Safe kernel build failed:\n{}",
                String::from_utf8_lossy(&r1.stderr)
            )));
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
            .map_err(|e| CliError::new(format!("spawn rustc bridge: {e}")))?;
        if !r2.status.success() {
            return Err(CliError::new(format!(
                "rustc cdylib bridge build failed:\n{}",
                String::from_utf8_lossy(&r2.stderr)
            )));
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
        args.push(format!("-I{}", repo.core_dir().display()));
        args.push(kernel_path.display().to_string());
        if !cfg!(target_os = "windows") {
            args.push("-lm".to_string());
        }
        args.push("-o".to_string());
        args.push(out_lib.display().to_string());

        let out = run_cc(&cc, &args)?;
        if !out.status.success() {
            return Err(CliError::new(format!(
                "C shared library build failed for {}:\n{}",
                kernel_path.display(),
                String::from_utf8_lossy(&out.stderr)
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x86_isa_flag_mapping() {
        let req = vec!["avx512f".into(), "avx512bw".into(), "avx512vbmi2".into()];
        assert_eq!(
            c_isa_flags("x86_64", &req, "linux"),
            vec!["-mavx512f", "-mavx512bw", "-mavx512vbmi2"]
        );
    }

    #[test]
    fn arm64_isa_flag_mapping_handles_macos_virtual_and_linux() {
        let req = vec!["neon".into(), "sha3".into(), "dotprod".into()];
        assert_eq!(
            c_isa_flags("arm64", &req, "macos"),
            vec!["-mcpu=native+dotprod+sha3"]
        );
        assert_eq!(
            c_isa_flags("arm64", &req, "linux"),
            vec!["-march=armv8.2-a+dotprod+sha3"]
        );
        assert!(c_isa_flags("arm64", &["neon".into()], "macos").is_empty());
    }

    #[test]
    fn resolve_timeout_handles_override_default_and_zero() {
        assert_eq!(resolve_timeout(Some(15), 60), Some(Duration::from_secs(15)));
        assert_eq!(resolve_timeout(Some(0), 60), None);
        if std::env::var("TOKBENCH_TIMEOUT_SECS").is_err() {
            assert_eq!(resolve_timeout(None, 42), Some(Duration::from_secs(42)));
        }
    }

    #[test]
    fn run_command_with_timeout_kills_hanging_child() {
        let mut cmd = if cfg!(target_os = "windows") {
            let mut c = Command::new("ping");
            c.args(["-n", "8", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("5");
            c
        };
        let start = Instant::now();
        let res = run_command_with_timeout(&mut cmd, Some(Duration::from_millis(200))).unwrap();
        assert!(
            matches!(res, TimedRunResult::TimedOut { .. }),
            "expected TimedOut for hanging process"
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "timeout kill took too long: {:?}",
            start.elapsed()
        );
    }
}
