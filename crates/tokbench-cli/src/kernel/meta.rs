use crate::error::{CliError, CliResult};
use crate::hardware::{HardwareProfile, normalize_arch, normalize_isa_feature, slugify};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KernelTier {
    Systems,
    Safe,
    Baseline,
}

impl KernelTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Systems => "systems",
            Self::Safe => "safe",
            Self::Baseline => "baseline",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Safe => "rs",
            Self::Systems | Self::Baseline => "c",
        }
    }

    pub fn parse(s: &str) -> CliResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "systems" => Ok(Self::Systems),
            "safe" => Ok(Self::Safe),
            "baseline" => Ok(Self::Baseline),
            other => Err(CliError::new(format!(
                "invalid tier `{other}` (expected `systems` or `safe`)"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetScope {
    Sku,
    Microarch,
    Isa,
    Generic,
}

impl TargetScope {
    pub fn parse(s: &str) -> CliResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sku" => Ok(Self::Sku),
            "microarch" => Ok(Self::Microarch),
            "isa" => Ok(Self::Isa),
            "generic" => Ok(Self::Generic),
            other => Err(CliError::new(format!(
                "invalid scope `{other}` (expected `sku`, `microarch`, `isa`, or `generic`)"
            ))),
        }
    }

    pub fn target_spec(self, hw: &HardwareProfile) -> String {
        match self {
            Self::Sku => format!("sku:{}", hw.sku_id),
            Self::Microarch => format!("microarch:{}", hw.microarch_id),
            Self::Isa => format!("isa:{}", hw.isa_family_id),
            Self::Generic => "generic".into(),
        }
    }

    pub fn file_prefix(self, hw: &HardwareProfile) -> String {
        match self {
            Self::Sku => hw.sku_id.clone(),
            Self::Microarch => hw.microarch_id.clone(),
            Self::Isa => hw.isa_family_id.clone(),
            Self::Generic => "generic".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelMeta {
    pub target: String,
    pub arch: String,
    pub requires: Vec<String>,
    pub tier: String,
    pub model: String,
    pub author: String,
    pub explicit_header: bool,
    pub has_arch_and_requires: bool,
}

impl KernelMeta {
    pub fn format_header_line(&self) -> String {
        let req = if self.requires.is_empty() {
            "none".to_string()
        } else {
            self.requires.join(",")
        };
        format!(
            "// tokbench-meta: target={} arch={} requires={} tier={} model={} author={}",
            self.target, self.arch, req, self.tier, self.model, self.author
        )
    }

    pub fn from_hardware(
        hw: &HardwareProfile,
        tier: KernelTier,
        scope: TargetScope,
        requires_override: Option<Vec<String>>,
        model: String,
        author: String,
    ) -> CliResult<Self> {
        let target = scope.target_spec(hw);
        let arch = match (tier, scope) {
            (KernelTier::Safe, TargetScope::Generic) | (_, TargetScope::Generic) => "any".into(),
            _ => hw.arch.clone(),
        };
        let mut requires = match requires_override {
            Some(list) => list
                .into_iter()
                .map(|r| normalize_isa_feature(&r))
                .filter(|r| !r.is_empty() && r != "none")
                .collect::<Vec<_>>(),
            None => default_requires_for(hw, tier, scope),
        };
        requires.sort();
        requires.dedup();

        if arch != "any" && !hw.supports_all_requires(&requires) {
            let missing: Vec<String> = requires
                .iter()
                .filter(|r| !hw.has_feature(r))
                .cloned()
                .collect();
            return Err(CliError::new(format!(
                "requested ISA features `{}` are not supported by this host (`{}` has: {})",
                missing.join(","),
                hw.cpu_model,
                hw.isa_features.join(",")
            )));
        }

        Ok(Self {
            target,
            arch,
            requires,
            tier: tier.as_str().into(),
            model: sanitize_meta_token(&model, "unknown"),
            author: sanitize_author(&author),
            explicit_header: true,
            has_arch_and_requires: true,
        })
    }

    pub fn validate(&self, expected_tier: KernelTier, strict: bool) -> Vec<String> {
        let mut errs = Vec::new();
        if !self.explicit_header && strict {
            errs.push("Missing `// tokbench-meta:` header on line 1".into());
            return errs;
        }
        if self.tier != expected_tier.as_str() {
            errs.push(format!(
                "Metadata `tier={}` does not match directory tier `{}`",
                self.tier,
                expected_tier.as_str()
            ));
        }
        if self.target.is_empty() {
            errs.push("Metadata `target` must not be empty".into());
        } else if strict {
            let valid_scoped = self.target == "generic"
                || self.target.starts_with("sku:")
                || self.target.starts_with("microarch:")
                || self.target.starts_with("isa:");
            if !valid_scoped {
                errs.push(format!(
                    "Metadata `target={}` must be `generic` or prefixed with `sku:`, `microarch:`, or `isa:`",
                    self.target
                ));
            }
        }
        if !matches!(
            self.arch.as_str(),
            "arm64" | "x86_64" | "riscv64" | "powerpc64" | "s390x" | "any"
        ) {
            errs.push(format!(
                "Metadata `arch={}` must be one of `arm64`, `x86_64`, `riscv64`, `powerpc64`, `s390x`, `any`",
                self.arch
            ));
        }
        if strict && !self.has_arch_and_requires {
            errs.push("Metadata must declare both `arch=...` and `requires=...`".into());
        }
        if self.model.is_empty() || self.model == "<your-model>" {
            errs.push("Metadata `model` must be a concrete non-empty value".into());
        }
        if self.author.is_empty() || self.author == "@<handle>" || self.author == "@yourhandle" {
            errs.push("Metadata `author` must be a real handle (e.g. `@yourhandle`)".into());
        }
        errs
    }
}

pub fn default_requires_for(
    hw: &HardwareProfile,
    tier: KernelTier,
    scope: TargetScope,
) -> Vec<String> {
    if tier == KernelTier::Safe || scope == TargetScope::Generic {
        return Vec::new();
    }
    match hw.arch.as_str() {
        "arm64" => hw.has_feature("neon").then(|| vec!["neon".into()]).unwrap_or_default(),
        "x86_64" => {
            if hw.has_feature("avx512f") && hw.has_feature("avx512bw") && hw.has_feature("avx512vl") {
                vec!["avx512f".into(), "avx512bw".into(), "avx512vl".into()]
            } else if hw.has_feature("avx2") {
                vec!["avx2".into()]
            } else if hw.has_feature("sse4_2") {
                vec!["sse4_2".into()]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

pub fn sanitize_strategy(strategy: &str) -> CliResult<String> {
    let s = slugify(strategy);
    if s.is_empty() {
        return Err(CliError::new(format!(
            "strategy `{strategy}` must contain alphanumeric characters"
        )));
    }
    if s.len() > 48 {
        return Err(CliError::new(format!("strategy `{s}` is too long (max 48 chars)")));
    }
    Ok(s)
}

pub fn sanitize_meta_token(val: &str, fallback: &str) -> String {
    let cleaned: String = val
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | ':') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn sanitize_author(author: &str) -> String {
    let a = sanitize_meta_token(author, "local");
    if a.starts_with('@') || a == "tokbench" || a == "local" {
        a
    } else {
        format!("@{a}")
    }
}

pub fn canonical_filename(
    hw: &HardwareProfile,
    tier: KernelTier,
    scope: TargetScope,
    strategy: &str,
) -> CliResult<String> {
    let strat = sanitize_strategy(strategy)?;
    let stem = format!("{}__{strat}", scope.file_prefix(hw));
    if !is_valid_kernel_stem(&stem) {
        return Err(CliError::new(format!(
            "generated kernel filename stem `{stem}` violates `[a-z0-9_]+`"
        )));
    }
    Ok(format!("{stem}.{}", tier.ext()))
}

pub fn is_valid_kernel_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn validate_kernel_filename(path: &Path, expected_tier: KernelTier) -> CliResult<()> {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| CliError::new("invalid UTF-8 kernel filename"))?;
    let ext = expected_tier.ext();
    let Some(stem) = fname.strip_suffix(&format!(".{ext}")) else {
        return Err(CliError::new(format!(
            "kernel `{fname}` has wrong extension for tier `{}` (expected `.{ext}`)",
            expected_tier.as_str()
        )));
    };
    if !is_valid_kernel_stem(stem) {
        return Err(CliError::new(format!(
            "kernel filename `{fname}` must match `^[a-z0-9_]+\\.{ext}$`"
        )));
    }
    Ok(())
}

pub fn replace_or_prepend_meta_header(src: &str, meta: &KernelMeta) -> String {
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

pub fn parse_or_infer_meta(path: &Path, content: &str, tier: KernelTier) -> KernelMeta {
    for line in content.lines().take(5) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("// tokbench-meta:")
            .or_else(|| trimmed.strip_prefix("//tokbench-meta:"))
        {
            let mut kv = BTreeMap::new();
            for tok in rest.split_whitespace() {
                if let Some((k, v)) = tok.split_once('=') {
                    kv.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let target = kv.get("target").cloned().unwrap_or_default();
            let has_arch = kv.contains_key("arch");
            let has_req = kv.contains_key("requires");
            let arch = kv
                .get("arch")
                .map(|a| normalize_arch(a))
                .unwrap_or_else(|| infer_arch_from_name(&target, path, tier));
            let requires = kv
                .get("requires")
                .map(|r| parse_requires_csv(r))
                .unwrap_or_else(|| infer_requires_from_source(content, &arch));
            return KernelMeta {
                target,
                arch,
                requires,
                tier: kv.get("tier").cloned().unwrap_or_else(|| tier.as_str().into()),
                model: kv.get("model").cloned().unwrap_or_else(|| "unknown".into()),
                author: kv.get("author").cloned().unwrap_or_else(|| "unknown".into()),
                explicit_header: true,
                has_arch_and_requires: has_arch && has_req,
            };
        }
    }

    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("generic");
    let (target, arch) = if tier == KernelTier::Baseline || stem == "baseline" || tier == KernelTier::Safe {
        ("generic".to_string(), "any".to_string())
    } else {
        let t = infer_legacy_target(stem);
        let a = infer_arch_from_name(&t, path, tier);
        (t, a)
    };
    let requires = infer_requires_from_source(content, &arch);
    KernelMeta {
        target,
        arch,
        requires,
        tier: tier.as_str().into(),
        model: "unknown".into(),
        author: "tokbench".into(),
        explicit_header: false,
        has_arch_and_requires: false,
    }
}

pub fn parse_requires_csv(csv: &str) -> Vec<String> {
    let mut out: Vec<String> = csv
        .split(',')
        .map(normalize_isa_feature)
        .filter(|s| !s.is_empty() && s != "none")
        .collect();
    out.sort();
    out.dedup();
    out
}

fn infer_legacy_target(stem: &str) -> String {
    if let Some((prefix, _)) = stem.split_once("__") {
        return prefix.to_string();
    }
    if stem.starts_with("apple_m3_pro_") {
        return "apple_m3_pro_arm64".into();
    }
    if stem.starts_with("apple_m4_") {
        return "microarch:apple_m4_series".into();
    }
    if stem.starts_with("apple_m3_") {
        return "microarch:apple_m3_series".into();
    }
    if stem.starts_with("amd_zen5_") {
        return "microarch:amd_zen5".into();
    }
    if stem.starts_with("graviton4_") {
        return "microarch:arm_neoverse_v2".into();
    }
    "generic".into()
}

fn infer_arch_from_name(target: &str, path: &Path, tier: KernelTier) -> String {
    if tier == KernelTier::Safe || tier == KernelTier::Baseline {
        return "any".into();
    }
    let hay = format!(
        "{} {}",
        target.to_ascii_lowercase(),
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    );
    if hay.contains("arm64")
        || hay.contains("aarch64")
        || hay.contains("apple_m")
        || hay.contains("neon")
        || hay.contains("neoverse")
        || hay.contains("graviton")
        || hay.contains("sve")
        || hay.contains("sme")
    {
        "arm64".into()
    } else if hay.contains("x86")
        || hay.contains("amd64")
        || hay.contains("avx")
        || hay.contains("sse")
        || hay.contains("zen")
        || hay.contains("ryzen")
        || hay.contains("intel")
    {
        "x86_64".into()
    } else {
        "any".into()
    }
}

fn infer_requires_from_source(src: &str, arch: &str) -> Vec<String> {
    let mut out = Vec::new();
    if arch == "arm64" {
        if src.contains("<arm_neon.h>") || src.contains("__ARM_NEON") {
            out.push("neon".into());
        }
        if src.contains("__ARM_FEATURE_DOTPROD") || src.contains("vdotq_s32") {
            out.push("dotprod".into());
        }
        if src.contains("__ARM_FEATURE_MATMUL_INT8") || src.contains("vmmlaq") {
            out.push("i8mm".into());
        }
        if src.contains("<arm_sve.h>") {
            out.push("sve".into());
        }
    } else if arch == "x86_64" {
        if src.contains("__AVX512F__") || src.contains("_mm512_") {
            out.push("avx512f".into());
        }
        if src.contains("__AVX2__") || src.contains("_mm256_") {
            out.push("avx2".into());
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::probe_hardware;

    #[test]
    fn roundtrip_meta_header() {
        let hw = probe_hardware();
        let meta = KernelMeta::from_hardware(
            &hw,
            KernelTier::Systems,
            TargetScope::Sku,
            None,
            "gemini-3".into(),
            "k2zoo".into(),
        )
        .unwrap();
        let line = meta.format_header_line();
        assert!(line.starts_with("// tokbench-meta: "));
        assert!(line.contains("author=@k2zoo"));

        let parsed = parse_or_infer_meta(Path::new("test.c"), &line, KernelTier::Systems);
        assert_eq!(parsed.target, meta.target);
        assert_eq!(parsed.arch, meta.arch);
        assert_eq!(parsed.requires, meta.requires);
        assert!(parsed.validate(KernelTier::Systems, true).is_empty());
    }

    #[test]
    fn canonical_filename_format() {
        let hw = probe_hardware();
        let name =
            canonical_filename(&hw, KernelTier::Systems, TargetScope::Sku, "NEON Unroll-64!")
                .unwrap();
        assert!(name.ends_with("__neon_unroll_64.c"));
        assert!(validate_kernel_filename(Path::new(&name), KernelTier::Systems).is_ok());
    }
}
