use super::meta::KernelTier;
use crate::error::{CliError, CliResult};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Value object encapsulating a validated `tokbench-kernels` repository layout.
#[derive(Debug, Clone)]
pub struct KernelsRepo {
    root: PathBuf,
}

impl KernelsRepo {
    /// Canonicalize `p` and strip Windows verbatim `\\?\` prefix so prefix matching,
    /// JSON paths, and downstream C/Rust/git invocations stay consistent across OSes.
    pub fn normalize_path(p: &Path) -> CliResult<PathBuf> {
        let canon = p
            .canonicalize()
            .map_err(|e| CliError::new(format!("canonicalize `{}`: {e}", p.display())))?;
        Ok(strip_windows_verbatim(canon))
    }

    fn is_valid_root(p: &Path) -> bool {
        p.join("core/tokbench_abi.h").is_file() && p.join("problems").is_dir()
    }

    pub fn discover(explicit: Option<&Path>) -> CliResult<Self> {
        if let Some(p) = explicit {
            if Self::is_valid_root(p) {
                return Ok(Self { root: Self::normalize_path(p)? });
            }
            return Err(CliError::new(format!(
                "`{}` is not a valid tokbench-kernels repository (missing core/tokbench_abi.h or problems/)",
                p.display()
            )));
        }

        let cwd = std::env::current_dir().map_err(|e| CliError::new(format!("cwd failed: {e}")))?;
        for anc in cwd.ancestors() {
            if Self::is_valid_root(anc) {
                return Ok(Self { root: Self::normalize_path(anc)? });
            }
            let sibling = anc.join("tokbench-kernels");
            if Self::is_valid_root(&sibling) {
                return Ok(Self { root: Self::normalize_path(&sibling)? });
            }
        }
        Err(CliError::new(
            "could not locate tokbench-kernels directory; run inside tokbench-kernels or pass --kernels-dir",
        ))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn core_dir(&self) -> PathBuf {
        self.root.join("core")
    }

    pub fn dist_dir(&self) -> PathBuf {
        self.root.join("dist")
    }

    pub fn abi_header_path(&self) -> PathBuf {
        self.core_dir().join("tokbench_abi.h")
    }

    pub fn build_dir(&self) -> PathBuf {
        self.root.join("build")
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("build/release_manifest.json")
    }

    pub fn records_path(&self) -> PathBuf {
        self.root.join("records.json")
    }

    pub fn safe_bridge_path(&self, problem: &str) -> PathBuf {
        self.core_dir().join("safe_ffi").join(format!("{problem}_bridge.rs"))
    }

    pub fn problem_dir(&self, problem: &str) -> CliResult<PathBuf> {
        let pdir = self.root.join("problems").join(problem);
        if !pdir.join("spec.json").is_file() {
            let avail = self.list_problems().join(", ");
            return Err(CliError::new(format!(
                "unknown problem `{problem}` (available: {avail})"
            )));
        }
        Ok(pdir)
    }

    pub fn baseline_path(&self, problem: &str) -> CliResult<PathBuf> {
        Ok(self.problem_dir(problem)?.join("kernels/baseline.c"))
    }

    pub fn verifier_path(&self, problem: &str) -> CliResult<PathBuf> {
        Ok(self.problem_dir(problem)?.join("verifier.c"))
    }

    pub fn spec_path(&self, problem: &str) -> CliResult<PathBuf> {
        Ok(self.problem_dir(problem)?.join("spec.json"))
    }

    pub fn ablations_dir(&self, problem: &str) -> CliResult<PathBuf> {
        Ok(self.problem_dir(problem)?.join("ablations"))
    }

    pub fn ablation_dir(&self, problem: &str, ablation: &str) -> CliResult<PathBuf> {
        if ablation.is_empty()
            || !ablation
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(CliError::new(format!(
                "invalid ablation slug `{ablation}` (expected lowercase alphanumeric + underscores)"
            )));
        }
        let dir = self.ablations_dir(problem)?.join(ablation);
        if !dir.join("harness.c").is_file() || !dir.join("spec.json").is_file() {
            let avail = self.list_ablations(problem)?;
            let hint = if avail.is_empty() {
                "none".to_string()
            } else {
                avail.join(", ")
            };
            return Err(CliError::new(format!(
                "unknown ablation `{ablation}` for problem `{problem}` (available: {hint})"
            )));
        }
        Ok(dir)
    }

    pub fn list_ablations(&self, problem: &str) -> CliResult<Vec<String>> {
        let dir = self.ablations_dir(problem)?;
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.join("harness.c").is_file()
                    && p.join("spec.json").is_file()
                    && let Some(name) = p.file_name().and_then(|s| s.to_str())
                {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn list_problems(&self) -> Vec<String> {
        let mut probs = Vec::new();
        if let Ok(entries) = fs::read_dir(self.root.join("problems")) {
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

    pub fn resolve_input_path(&self, p: &Path) -> PathBuf {
        if p.is_file() {
            p.to_path_buf()
        } else {
            self.root.join(p)
        }
    }

    pub fn relative_slash(&self, abs: &Path) -> String {
        let rel = abs.strip_prefix(&self.root).unwrap_or(abs);
        rel.display().to_string().replace('\\', "/")
    }

    pub fn infer_problem_and_tier(&self, kernel_path: &Path) -> CliResult<(String, KernelTier)> {
        let abs_kernel = Self::normalize_path(kernel_path).map_err(|e| {
            CliError::new(format!("kernel path `{}` not found: {e}", kernel_path.display()))
        })?;
        let rel = abs_kernel.strip_prefix(&self.root).map_err(|_| {
            CliError::new(format!(
                "kernel `{}` is outside kernels_dir `{}`",
                abs_kernel.display(),
                self.root.display()
            ))
        })?;
        let comps: Vec<&str> = rel
            .components()
            .map(|c| c.as_os_str().to_str().unwrap_or(""))
            .collect();
        if comps.len() == 4
            && comps[0] == "problems"
            && comps[2] == "kernels"
            && comps[3] == "baseline.c"
        {
            self.problem_dir(comps[1])?;
            return Ok((comps[1].to_string(), KernelTier::Baseline));
        }
        if comps.len() == 5 && comps[0] == "problems" && comps[2] == "kernels" {
            let tier = match comps[3] {
                "systems" => KernelTier::Systems,
                "safe" => KernelTier::Safe,
                other => {
                    return Err(CliError::new(format!(
                        "kernel must live under `kernels/systems/` or `kernels/safe/`, found `{other}`"
                    )));
                }
            };
            self.problem_dir(comps[1])?;
            return Ok((comps[1].to_string(), tier));
        }
        Err(CliError::new(format!(
            "kernel path `{}` does not match `problems/<id>/kernels/{{systems,safe}}/<name>.{{c,rs}}`",
            rel.display()
        )))
    }

    /// Validates an ablation variant path strictly matching
    /// `problems/<id>/ablations/<topic>/variants/[a-z0-9_]+.c` inside an existing ablation.
    /// Rejects `harness.c`, `ablation_common.h`, `spec.json`, `README.md`, etc.
    pub fn infer_ablation_variant(
        &self,
        variant_path: &Path,
    ) -> CliResult<(String, String, String)> {
        let abs = Self::normalize_path(variant_path).map_err(|e| {
            CliError::new(format!(
                "ablation variant path `{}` not found: {e}",
                variant_path.display()
            ))
        })?;
        let rel = abs.strip_prefix(&self.root).map_err(|_| {
            CliError::new(format!(
                "ablation variant `{}` is outside kernels_dir `{}`",
                abs.display(),
                self.root.display()
            ))
        })?;
        let comps: Vec<&str> = rel
            .components()
            .map(|c| c.as_os_str().to_str().unwrap_or(""))
            .collect();
        if comps.len() == 6
            && comps[0] == "problems"
            && comps[2] == "ablations"
            && comps[4] == "variants"
        {
            let problem = comps[1];
            let ablation = comps[3];
            let fname = comps[5];
            let Some(stem) = fname.strip_suffix(".c") else {
                return Err(CliError::new(format!(
                    "ablation variant `{fname}` must end with `.c`"
                )));
            };
            if stem.is_empty()
                || !stem
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(CliError::new(format!(
                    "ablation variant `{fname}` must use lowercase alphanumeric + underscores"
                )));
            }
            self.ablation_dir(problem, ablation)?;
            return Ok((
                problem.to_string(),
                ablation.to_string(),
                fname.to_string(),
            ));
        }
        Err(CliError::new(format!(
            "path `{}` does not match `problems/<id>/ablations/<topic>/variants/<name>.c`",
            rel.display()
        )))
    }

    pub fn list_kernel_files(
        &self,
        problem: &str,
        tier_filter: Option<KernelTier>,
    ) -> CliResult<Vec<(PathBuf, KernelTier)>> {
        let pdir = self.problem_dir(problem)?;
        let mut files = Vec::new();
        let baseline = pdir.join("kernels/baseline.c");
        if baseline.is_file() {
            files.push((baseline, KernelTier::Baseline));
        }
        if matches!(tier_filter, None | Some(KernelTier::Systems)) {
            files.extend(read_sorted_ext(&pdir.join("kernels/systems"), "c", KernelTier::Systems));
        }
        if matches!(tier_filter, None | Some(KernelTier::Safe)) {
            files.extend(read_sorted_ext(&pdir.join("kernels/safe"), "rs", KernelTier::Safe));
        }
        Ok(files)
    }

    /// Returns git-tracked relative slash-separated paths when inside a git worktree,
    /// or `None` when not a git repository (e.g., extracted tarballs or temp test fixtures).
    pub fn git_tracked_files(&self) -> Option<HashSet<String>> {
        if !self.root.join(".git").exists() {
            return None;
        }
        let out = Command::new("git")
            .args(["-C", &self.root.display().to_string(), "ls-files", "-z"])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let mut set = HashSet::new();
        for entry in out.stdout.split(|&b| b == 0) {
            if entry.is_empty() {
                continue;
            }
            if let Ok(s) = std::str::from_utf8(entry) {
                set.insert(s.replace('\\', "/"));
            }
        }
        Some(set)
    }

    /// Returns dirty/untracked files, falling back to `origin/main...HEAD` diff when working tree is clean.
    pub fn git_changed_files(&self) -> CliResult<Vec<String>> {
        let st = Command::new("git")
            .args(["-C", &self.root.display().to_string(), "status", "--porcelain"])
            .output()
            .map_err(|e| CliError::new(format!("git status: {e}")))?;
        let mut changed = Vec::new();
        for line in String::from_utf8_lossy(&st.stdout).lines() {
            if line.len() < 4 {
                continue;
            }
            let part = line[3..].trim();
            let actual = part.rsplit(" -> ").next().unwrap_or(part).trim_matches('"');
            if !actual.is_empty() {
                changed.push(actual.to_string());
            }
        }
        if changed.is_empty() {
            if let Ok(d) = Command::new("git")
                .args([
                    "-C",
                    &self.root.display().to_string(),
                    "diff",
                    "--name-only",
                    "origin/main...HEAD",
                ])
                .output()
            {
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
        Ok(changed)
    }
}

fn strip_windows_verbatim(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = p.to_str() {
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                if !stripped.starts_with("UNC\\") {
                    return PathBuf::from(stripped);
                }
            }
        }
    }
    p
}

fn read_sorted_ext(dir: &Path, ext: &str, tier: KernelTier) -> Vec<(PathBuf, KernelTier)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some(ext))
        .collect();
    list.sort();
    list.into_iter().map(|p| (p, tier)).collect()
}
