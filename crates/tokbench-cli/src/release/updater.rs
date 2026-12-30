//! Self-update engine for `tokbench update`:
//! - Resolves latest release tag via GitHub `/releases/latest` redirect (no API rate limit).
//! - Verifies downloaded archive against `SHA256SUMS.txt` using SHA-256 before extraction.
//! - Sanity-checks the extracted binary (`--version`) before swapping.
//! - Atomically replaces the executable on Unix and safely renames the running `.exe` on Windows.

use crate::error::{CliError, CliResult};
use crate::kernel::repo::KernelsRepo;
use crate::release::signing;
use crate::toolchain::TempWorkDir;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const DEFAULT_RELEASE_REPO: &str = "tokbench/platform";
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const HTTP_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    TarGz,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReleaseAssetSpec {
    archive_name: &'static str,
    bin_name: &'static str,
    kind: ArchiveKind,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateOutput {
    pub ok: bool,
    pub status: String,
    pub current_version: String,
    pub latest_version: String,
    pub latest_tag: String,
    pub update_available: bool,
    pub updated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub binary_path: String,
    pub release_url: String,
}

pub struct UpdateOptions<'a> {
    pub check_only: bool,
    pub target_version: Option<&'a str>,
    pub force: bool,
    pub install_path: Option<&'a Path>,
}

pub fn run_self_update(opts: UpdateOptions<'_>) -> CliResult<UpdateOutput> {
    let repo = release_repo();
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let target_path = resolve_target_binary_path(opts.install_path)?;
    cleanup_stale_backup(&target_path);

    let (latest_tag, latest_version) = match opts.target_version {
        Some(raw) => {
            let tag = normalize_release_tag(raw)?;
            let ver = strip_tag_prefix(&tag).to_string();
            (tag, ver)
        }
        None => resolve_latest_release(&repo)?,
    };

    let release_url = format!("https://github.com/{repo}/releases/tag/{latest_tag}");
    let update_available = match opts.target_version {
        Some(_) => latest_version != current_version,
        None => is_newer_version(&latest_version, &current_version),
    };

    if opts.check_only {
        return Ok(UpdateOutput {
            ok: true,
            status: if update_available {
                "update_available"
            } else {
                "up_to_date"
            }
            .into(),
            current_version,
            latest_version,
            latest_tag,
            update_available,
            updated: false,
            sha256: None,
            binary_path: target_path.display().to_string(),
            release_url,
        });
    }

    if !update_available && !opts.force {
        return Ok(UpdateOutput {
            ok: true,
            status: "up_to_date".into(),
            current_version,
            latest_version,
            latest_tag,
            update_available: false,
            updated: false,
            sha256: None,
            binary_path: target_path.display().to_string(),
            release_url,
        });
    }

    let spec = host_release_asset()?;
    let base_url = format!("https://github.com/{repo}/releases/download/{latest_tag}");
    let archive_url = format!("{base_url}/{}", spec.archive_name);
    let sums_url = format!("{base_url}/SHA256SUMS.txt");

    eprintln!(
        "Downloading {} ({current_version} -> {latest_version})...",
        spec.archive_name
    );
    let sums_bytes = http_get_bytes(&sums_url)?;
    let sums_text = String::from_utf8(sums_bytes)
        .map_err(|e| CliError::new(format!("SHA256SUMS.txt is not valid UTF-8: {e}")))?;
    let expected_sha = parse_sha256sums(&sums_text, spec.archive_name).ok_or_else(|| {
        CliError::new(format!(
            "SHA256SUMS.txt for `{latest_tag}` is missing an entry for `{}`",
            spec.archive_name
        ))
    })?;

    let archive_bytes = http_get_bytes(&archive_url)?;
    let actual_sha = signing::sha256_hex(&archive_bytes);
    if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
        return Err(CliError::new(format!(
            "SHA-256 mismatch for `{}`: expected {expected_sha}, got {actual_sha}",
            spec.archive_name
        )));
    }

    let tmp = TempWorkDir::new("tb_update")?;
    let archive_path = tmp.path().join(spec.archive_name);
    fs::write(&archive_path, &archive_bytes)
        .map_err(|e| CliError::new(format!("write archive {}: {e}", archive_path.display())))?;

    let extracted_bin = extract_binary(&archive_path, tmp.path(), spec)?;
    set_executable_permissions(&extracted_bin)?;
    verify_extracted_binary(&extracted_bin)?;
    replace_executable(&extracted_bin, &target_path)?;

    eprintln!(
        "Updated tokbench ({current_version} -> {latest_version}, sha256={}) -> {}",
        &actual_sha[..16],
        target_path.display()
    );

    Ok(UpdateOutput {
        ok: true,
        status: "updated".into(),
        current_version,
        latest_version,
        latest_tag,
        update_available,
        updated: true,
        sha256: Some(actual_sha),
        binary_path: target_path.display().to_string(),
        release_url,
    })
}

fn release_repo() -> String {
    std::env::var("TOKBENCH_RELEASE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_REPO.to_string())
}

fn user_agent() -> String {
    format!("tokbench-cli/{}", env!("CARGO_PKG_VERSION"))
}

fn host_release_asset() -> CliResult<ReleaseAssetSpec> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-linux-x86_64.tar.gz",
            bin_name: "tokbench",
            kind: ArchiveKind::TarGz,
        }),
        ("linux", "aarch64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-linux-arm64.tar.gz",
            bin_name: "tokbench",
            kind: ArchiveKind::TarGz,
        }),
        ("macos", "x86_64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-macos-x86_64.tar.gz",
            bin_name: "tokbench",
            kind: ArchiveKind::TarGz,
        }),
        ("macos", "aarch64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-macos-arm64.tar.gz",
            bin_name: "tokbench",
            kind: ArchiveKind::TarGz,
        }),
        ("windows", "x86_64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-windows-x86_64.zip",
            bin_name: "tokbench.exe",
            kind: ArchiveKind::Zip,
        }),
        ("windows", "aarch64") => Ok(ReleaseAssetSpec {
            archive_name: "tokbench-windows-arm64.zip",
            bin_name: "tokbench.exe",
            kind: ArchiveKind::Zip,
        }),
        (os, arch) => Err(CliError::new(format!(
            "no prebuilt tokbench release binary for `{os}/{arch}`; update from source with `cargo install --git https://github.com/tokbench/platform tokbench-cli`"
        ))),
    }
}

fn resolve_target_binary_path(explicit: Option<&Path>) -> CliResult<PathBuf> {
    let raw = match explicit {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe()
            .map_err(|e| CliError::new(format!("failed to locate current tokbench binary: {e}")))?,
    };
    if raw.exists() {
        KernelsRepo::normalize_path(&raw)
    } else {
        Ok(raw)
    }
}

fn resolve_latest_release(repo: &str) -> CliResult<(String, String)> {
    let url = format!("https://github.com/{repo}/releases/latest");
    // Probe 302 redirect first without downloading the release HTML page (avoids GitHub API rate limits)
    let no_redirect = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .user_agent(&user_agent())
        .build();

    let resp = no_redirect
        .get(&url)
        .call()
        .map_err(|e| CliError::new(format!("failed to check latest release at {url}: {e}")))?;

    if let Some(loc) = resp.header("location")
        && let Some(tag) = extract_tag_from_release_url(loc)
    {
        let ver = strip_tag_prefix(&tag).to_string();
        return Ok((tag, ver));
    }

    // Fallback: follow redirects and inspect final URL
    let agent = ureq::AgentBuilder::new()
        .redirects(5)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .user_agent(&user_agent())
        .build();
    let final_resp = agent
        .get(&url)
        .call()
        .map_err(|e| CliError::new(format!("failed to resolve latest release at {url}: {e}")))?;
    let final_url = final_resp.get_url().to_string();
    let tag = extract_tag_from_release_url(&final_url).ok_or_else(|| {
        CliError::new(format!(
            "could not parse release tag from redirect URL `{final_url}`"
        ))
    })?;
    let ver = strip_tag_prefix(&tag).to_string();
    Ok((tag, ver))
}

fn http_get_bytes(url: &str) -> CliResult<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .redirects(10)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .user_agent(&user_agent())
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| CliError::new(format!("GET {url} failed: {e}")))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_ARCHIVE_BYTES)
        .read_to_end(&mut buf)
        .map_err(|e| CliError::new(format!("read response body from {url}: {e}")))?;
    Ok(buf)
}

fn extract_binary(
    archive_path: &Path,
    extract_dir: &Path,
    spec: ReleaseAssetSpec,
) -> CliResult<PathBuf> {
    let status = match spec.kind {
        ArchiveKind::TarGz => Command::new("tar")
            .arg("-xzf")
            .arg(archive_path)
            .arg("-C")
            .arg(extract_dir)
            .arg(spec.bin_name)
            .output()
            .map_err(|e| CliError::new(format!("failed to run `tar`: {e}")))?,
        ArchiveKind::Zip => {
            // Windows 10/11 ships built-in bsdtar (`tar -xf`); fall back to PowerShell Expand-Archive
            let tar_try = Command::new("tar")
                .arg("-xf")
                .arg(archive_path)
                .arg("-C")
                .arg(extract_dir)
                .output();
            match tar_try {
                Ok(out) if out.status.success() => out,
                _ => {
                    let ps_cmd = format!(
                        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                        archive_path.display().to_string().replace('\'', "''"),
                        extract_dir.display().to_string().replace('\'', "''")
                    );
                    Command::new("powershell")
                        .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
                        .output()
                        .map_err(|e| {
                            CliError::new(format!("failed to extract zip via tar/powershell: {e}"))
                        })?
                }
            }
        }
    };
    if !status.status.success() {
        return Err(CliError::new(format!(
            "failed to extract `{}`:\n{}",
            spec.archive_name,
            String::from_utf8_lossy(&status.stderr).trim()
        )));
    }
    let bin = extract_dir.join(spec.bin_name);
    if !bin.is_file() {
        return Err(CliError::new(format!(
            "extracted archive `{}` did not contain `{}`",
            spec.archive_name, spec.bin_name
        )));
    }
    Ok(bin)
}

fn set_executable_permissions(path: &Path) -> CliResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| CliError::new(format!("stat {}: {e}", path.display())))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms)
            .map_err(|e| CliError::new(format!("chmod {}: {e}", path.display())))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn verify_extracted_binary(bin: &Path) -> CliResult<()> {
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| CliError::new(format!("sanity check `{}` failed: {e}", bin.display())))?;
    if !out.status.success() {
        return Err(CliError::new(format!(
            "downloaded binary failed `--version` sanity check: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if !text.trim().starts_with("tokbench ") {
        return Err(CliError::new(format!(
            "downloaded binary returned unexpected `--version` output: `{}`",
            text.trim()
        )));
    }
    Ok(())
}

fn stale_backup_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".old");
    PathBuf::from(os)
}

fn cleanup_stale_backup(target: &Path) {
    let backup = stale_backup_path(target);
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
}

/// Replaces `target` safely by staging into the same directory first (guaranteeing same-filesystem
/// atomic `rename` on Unix and safe running-binary swap via `.old` on Windows).
fn replace_executable(new_bin: &Path, target: &Path) -> CliResult<()> {
    let parent = target.parent().ok_or_else(|| {
        CliError::new(format!(
            "cannot determine parent directory for `{}`",
            target.display()
        ))
    })?;
    fs::create_dir_all(parent)
        .map_err(|e| CliError::new(format!("mkdir {}: {e}", parent.display())))?;

    let staged = parent.join(format!(".tokbench.update.{}.tmp", std::process::id()));
    fs::copy(new_bin, &staged).map_err(|e| {
        CliError::new(format!(
            "failed to stage updated binary at `{}` (check write permissions on `{}`): {e}",
            staged.display(),
            parent.display()
        ))
    })?;
    set_executable_permissions(&staged)?;

    #[cfg(windows)]
    {
        let backup = stale_backup_path(target);
        let _ = fs::remove_file(&backup);
        let had_existing = target.exists();
        if had_existing {
            if let Err(e) = fs::rename(target, &backup) {
                let _ = fs::remove_file(&staged);
                return Err(CliError::new(format!(
                    "failed to move running binary `{}` -> `{}`: {e}",
                    target.display(),
                    backup.display()
                )));
            }
        }
        if let Err(e) = fs::rename(&staged, target) {
            if had_existing {
                let _ = fs::rename(&backup, target);
            }
            let _ = fs::remove_file(&staged);
            return Err(CliError::new(format!(
                "failed to install updated binary at `{}`: {e}",
                target.display()
            )));
        }
        let _ = fs::remove_file(&backup);
        Ok(())
    }

    #[cfg(not(windows))]
    {
        if let Err(e) = fs::rename(&staged, target) {
            let _ = fs::remove_file(&staged);
            return Err(CliError::new(format!(
                "failed to atomically replace `{}`: {e}",
                target.display()
            )));
        }
        Ok(())
    }
}

/* ---- Pure Parsing & Version Comparison Helpers ---- */

fn normalize_release_tag(raw: &str) -> CliResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CliError::new("version tag must not be empty"));
    }
    let tag = if trimmed.starts_with("cli-v") {
        trimmed.to_string()
    } else if let Some(rest) = trimmed.strip_prefix('v') {
        format!("cli-v{rest}")
    } else {
        format!("cli-v{trimmed}")
    };
    let ver = strip_tag_prefix(&tag);
    parse_semver(ver).ok_or_else(|| {
        CliError::new(format!(
            "invalid version `{raw}` (expected semver like `0.1.5` or `cli-v0.1.5`)"
        ))
    })?;
    Ok(tag)
}

fn strip_tag_prefix(tag: &str) -> &str {
    tag.trim()
        .strip_prefix("cli-v")
        .or_else(|| tag.trim().strip_prefix('v'))
        .unwrap_or(tag.trim())
}

fn extract_tag_from_release_url(url: &str) -> Option<String> {
    let (_, tail) = url.split_once("/releases/tag/")?;
    let tag = tail.split(['?', '#', '/']).next()?.trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let core = strip_tag_prefix(s).split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => latest.trim() != current.trim(),
    }
}

fn parse_sha256sums(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let name = name_raw.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("0.1.5"), Some((0, 1, 5)));
        assert_eq!(parse_semver("cli-v0.1.5"), Some((0, 1, 5)));
        assert_eq!(parse_semver("v1.2.3-rc.1"), Some((1, 2, 3)));
        assert_eq!(parse_semver("invalid"), None);

        assert!(is_newer_version("0.1.5", "0.1.4"));
        assert!(is_newer_version("0.2.0", "0.1.9"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("0.1.4", "0.1.4"));
        assert!(!is_newer_version("0.1.3", "0.1.4"));
    }

    #[test]
    fn normalize_tag_and_extract_from_redirect_url() {
        assert_eq!(normalize_release_tag("0.1.5").unwrap(), "cli-v0.1.5");
        assert_eq!(normalize_release_tag("v0.1.5").unwrap(), "cli-v0.1.5");
        assert_eq!(normalize_release_tag("cli-v0.1.5").unwrap(), "cli-v0.1.5");
        assert!(normalize_release_tag("not-a-ver").is_err());

        assert_eq!(
            extract_tag_from_release_url(
                "https://github.com/tokbench/platform/releases/tag/cli-v0.1.5"
            ),
            Some("cli-v0.1.5".into())
        );
        assert_eq!(
            extract_tag_from_release_url(
                "https://github.com/tokbench/platform/releases/tag/cli-v0.1.5?foo=1"
            ),
            Some("cli-v0.1.5".into())
        );
        assert_eq!(
            extract_tag_from_release_url("https://github.com/tokbench/platform/releases"),
            None
        );
    }

    #[test]
    fn parse_sha256sums_handles_standard_and_binary_star_formats() {
        let h1 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let h2 = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
        let body = format!(
            "{h1}  tokbench-linux-x86_64.tar.gz\n{h2} *tokbench-windows-x86_64.zip\n"
        );
        assert_eq!(
            parse_sha256sums(&body, "tokbench-linux-x86_64.tar.gz").as_deref(),
            Some(h1)
        );
        assert_eq!(
            parse_sha256sums(&body, "tokbench-windows-x86_64.zip").as_deref(),
            Some(h2.to_ascii_lowercase().as_str())
        );
        assert_eq!(parse_sha256sums(&body, "missing.tar.gz"), None);
    }

    #[test]
    fn replace_executable_atomically_swaps_target_file() {
        let tmp = TempWorkDir::new("tb_replace_test").unwrap();
        let target = tmp.path().join("tokbench_dummy");
        let new_bin = tmp.path().join("new_tokbench_dummy");
        fs::write(&target, b"old-binary-v0.1.4").unwrap();
        fs::write(&new_bin, b"new-binary-v0.1.5").unwrap();

        replace_executable(&new_bin, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-binary-v0.1.5");
        assert!(!stale_backup_path(&target).exists());
    }
}
