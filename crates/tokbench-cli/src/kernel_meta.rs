use crate::hw_probe::{HardwareProfile, normalize_arch, normalize_isa_feature, slugify};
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
            KernelTier::Systems => "systems",
            KernelTier::Safe => "safe",
            KernelTier::Baseline => "baseline",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            KernelTier::Safe => "rs",
            KernelTier::Systems | KernelTier::Baseline => "c",
        }
    }

    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "systems" => Ok(KernelTier::Systems),
            "safe" => Ok(KernelTier::Safe),
            "baseline" => Ok(KernelTier::Baseline),
            other => Err(format!("invalid tier `{other}` (expected `systems` or `safe`)")),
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
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sku" => Ok(TargetScope::Sku),
            "microarch" => Ok(TargetScope::Microarch),
            "isa" => Ok(TargetScope::Isa),
            "generic" => Ok(TargetScope::Generic),
            other => Err(format!(
                "invalid scope `{other}` (expected `sku`, `microarch`, `isa`, or `generic`)"
            )),
        }
    }

    pub fn target_spec(self, hw: &HardwareProfile) -> String {
        match self {
            TargetScope::Sku => format!("sku:{}", hw.sku_id),
            TargetScope::Microarch => format!("microarch:{}", hw.microarch_id),
            TargetScope::Isa => format!("isa:{}", hw.isa_family_id),
            TargetScope::Generic => "generic".into(),
        }
    }

    pub fn file_prefix(self, hw: &HardwareProfile) -> String {
        match self {
            TargetScope::Sku => hw.sku_id.clone(),
            TargetScope::Microarch => hw.microarch_id.clone(),
            TargetScope::Isa => hw.isa_family_id.clone(),
            TargetScope::Generic => "generic".into(),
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
    /// True if parsed from a `// tokbench-meta:` header (false if inferred from legacy file without header).
    pub explicit_header: bool,
    /// True if `arch` and `requires` were explicitly declared in the header (v2 canonical metadata).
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
    ) -> Result<Self, String> {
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

        // Ensure every declared required ISA feature is actually supported by this host when targeting local CPU
        if arch != "any" && !hw.supports_all_requires(&requires) {
            let missing: Vec<String> = requires
                .iter()
                .filter(|r| !hw.has_feature(r))
                .cloned()
                .collect();
            return Err(format!(
                "requested ISA features `{}` are not supported by this host (`{}` has: {})",
                missing.join(","),
                hw.cpu_model,
                hw.isa_features.join(",")
            ));
        }

        let model_clean = sanitize_meta_token(&model, "unknown");
        let author_clean = sanitize_author(&author);

        Ok(KernelMeta {
            target,
            arch,
            requires,
            tier: tier.as_str().into(),
            model: model_clean,
            author: author_clean,
            explicit_header: true,
            has_arch_and_requires: true,
        })
    }

    /// Strict validation enforced on newly scaffolded kernels & PRs.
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

pub fn default_requires_for(hw: &HardwareProfile, tier: KernelTier, scope: TargetScope) -> Vec<String> {
    if tier == KernelTier::Safe || scope == TargetScope::Generic {
        return Vec::new();
    }
    match hw.arch.as_str() {
        "arm64" => {
            if hw.has_feature("neon") {
                vec!["neon".into()]
            } else {
                Vec::new()
            }
        }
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

pub fn sanitize_strategy(strategy: &str) -> Result<String, String> {
    let s = slugify(strategy);
    if s.is_empty() {
        return Err(format!("strategy `{strategy}` must contain alphanumeric characters"));
    }
    if s.len() > 48 {
        return Err(format!("strategy `{s}` is too long (max 48 chars)"));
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

pub fn canonical_filename(hw: &HardwareProfile, tier: KernelTier, scope: TargetScope, strategy: &str) -> Result<String, String> {
    let strat = sanitize_strategy(strategy)?;
    let prefix = scope.file_prefix(hw);
    let stem = format!("{prefix}__{strat}");
    if !is_valid_kernel_stem(&stem) {
        return Err(format!("generated kernel filename stem `{stem}` violates `[a-z0-9_]+`"));
    }
    Ok(format!("{stem}.{}", tier.ext()))
}

pub fn is_valid_kernel_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn validate_kernel_filename(path: &Path, expected_tier: KernelTier) -> Result<(), String> {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "invalid UTF-8 kernel filename".to_string())?;
    let expected_ext = expected_tier.ext();
    let Some(stem) = fname.strip_suffix(&format!(".{expected_ext}")) else {
        return Err(format!(
            "kernel `{fname}` has wrong extension for tier `{}` (expected `.{expected_ext}`)",
            expected_tier.as_str()
        ));
    };
    if !is_valid_kernel_stem(stem) {
        return Err(format!(
            "kernel filename `{fname}` must match `^[a-z0-9_]+\\.{expected_ext}$`"
        ));
    }
    Ok(())
}

/// Parse `// tokbench-meta:` from the first 5 non-empty lines of a kernel file.
/// Falls back to inferring metadata from filename/tier for legacy kernels without a header.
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
            let parsed_tier = kv
                .get("tier")
                .cloned()
                .unwrap_or_else(|| tier.as_str().to_string());
            let model = kv.get("model").cloned().unwrap_or_else(|| "unknown".into());
            let author = kv.get("author").cloned().unwrap_or_else(|| "unknown".into());
            return KernelMeta {
                target,
                arch,
                requires,
                tier: parsed_tier,
                model,
                author,
                explicit_header: true,
                has_arch_and_requires: has_arch && has_req,
            };
        }
    }

    // Legacy file without explicit `// tokbench-meta:` header (e.g. `baseline.c` or early M3 Pro kernels)
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("generic");
    let (target, arch) = if tier == KernelTier::Baseline || stem == "baseline" {
        ("generic".to_string(), "any".to_string())
    } else if tier == KernelTier::Safe {
        ("generic".to_string(), "any".to_string())
    } else {
        let inferred_target = infer_legacy_target(stem);
        let inferred_arch = infer_arch_from_name(&inferred_target, path, tier);
        (inferred_target, inferred_arch)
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
        .map(|s| normalize_isa_feature(s))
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
        path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase()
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
    } else if arch == "arm64" && os != "macos" {
        // On macOS, `-mcpu=native` already exposes Apple Silicon features cleanly;
        // on Linux ARM64, explicitly enable extensions if requested beyond baseline armv8-a.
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
                "sha3" => exts.push("sha3"),
                _ => {}
            }
        }
        exts.sort();
        exts.dedup();
        if !exts.is_empty() {
            flags.push(format!("-march=armv8.2-a+{}", exts.join("+")));
        }
    }
    flags
}

/// Generate a compiling starter stub for Safe Rust tier matching `core/safe_ffi/<problem>_bridge.rs`.
pub fn safe_rust_starter(problem: &str, meta: &KernelMeta) -> Result<String, String> {
    let header = meta.format_header_line();
    let body = match problem {
        "utf8_validate" => {
            r#"#![forbid(unsafe_code)]

pub fn utf8_validate(src: &[u8]) -> bool {
    core::str::from_utf8(src).is_ok()
}
"#
        }
        "varint_decode" => {
            r#"#![forbid(unsafe_code)]

pub fn varint_decode(src: &[u8], dst: &mut [u64]) -> usize {
    let mut pos = 0usize;
    let mut out = 0usize;
    while out < dst.len() && pos < src.len() {
        let mut val = 0u64;
        let mut shift = 0u32;
        let mut done = false;
        while pos < src.len() && shift < 64 {
            let b = src[pos];
            pos += 1;
            if shift == 63 && b > 1 {
                return out;
            }
            val |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                done = true;
                break;
            }
            shift += 7;
        }
        if !done {
            return out;
        }
        dst[out] = val;
        out += 1;
    }
    out
}
"#
        }
        "u32_intersect" => {
            r#"#![forbid(unsafe_code)]

pub fn u32_intersect(a: &[u32], b: &[u32], out: &mut [u32]) -> usize {
    let (mut i, mut j, mut k) = (0usize, 0usize, 0usize);
    while i < a.len() && j < b.len() {
        let va = a[i];
        let vb = b[j];
        if va == vb {
            out[k] = va;
            k += 1;
            i += 1;
            j += 1;
        } else if va < vb {
            i += 1;
        } else {
            j += 1;
        }
    }
    k
}
"#
        }
        "q4_gemv" => {
            r#"#![forbid(unsafe_code)]

fn fp16_to_fp32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let mut exp = ((h >> 10) & 0x1F) as u32;
    let mut mant = (h & 0x03FF) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            exp = 1;
            while (mant & 0x0400) == 0 {
                mant <<= 1;
                exp -= 1;
            }
            mant &= 0x03FF;
            sign | ((exp + 112) << 23) | (mant << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

pub fn q4_gemv(w_bytes: &[u8], x_bytes: &[u8], y: &mut [f32], rows: usize, cols: usize) {
    let nb = cols / 32;
    for r in 0..rows {
        let mut acc = 0.0f32;
        for b in 0..nb {
            let wo = (r * nb + b) * 18;
            let xo = b * 36;
            let dw = fp16_to_fp32(u16::from_le_bytes([w_bytes[wo], w_bytes[wo + 1]]));
            let dx = f32::from_le_bytes([x_bytes[xo], x_bytes[xo + 1], x_bytes[xo + 2], x_bytes[xo + 3]]);
            let mut isum = 0i32;
            for j in 0..16 {
                let q = w_bytes[wo + 2 + j];
                let q0 = (q & 0x0F) as i32 - 8;
                let q1 = (q >> 4) as i32 - 8;
                let x0 = x_bytes[xo + 4 + j] as i8 as i32;
                let x1 = x_bytes[xo + 4 + 16 + j] as i8 as i32;
                isum += q0 * x0 + q1 * x1;
            }
            acc += (dw * dx) * (isum as f32);
        }
        y[r] = acc;
    }
}
"#
        }
        "lz4_block_decode" => {
            r#"#![forbid(unsafe_code)]

pub fn lz4_block_decode(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    let mut ip = 0usize;
    let mut op = 0usize;
    while ip < src.len() {
        let token = src[ip];
        ip += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if ip >= src.len() { return None; }
                let s = src[ip] as usize;
                ip += 1;
                lit_len = lit_len.checked_add(s)?;
                if s != 255 { break; }
            }
        }
        if ip.checked_add(lit_len)? > src.len() || op.checked_add(lit_len)? > dst.len() {
            return None;
        }
        dst[op..op + lit_len].copy_from_slice(&src[ip..ip + lit_len]);
        ip += lit_len;
        op += lit_len;
        if ip == src.len() {
            return Some(op);
        }
        if ip + 2 > src.len() {
            return None;
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > op {
            return None;
        }
        let mut match_len = ((token & 0x0F) as usize) + 4;
        if (token & 0x0F) == 15 {
            loop {
                if ip >= src.len() { return None; }
                let s = src[ip] as usize;
                ip += 1;
                match_len = match_len.checked_add(s)?;
                if s != 255 { break; }
            }
        }
        if op.checked_add(match_len)? > dst.len() {
            return None;
        }
        let mut mpos = op - offset;
        for _ in 0..match_len {
            dst[op] = dst[mpos];
            op += 1;
            mpos += 1;
        }
    }
    Some(op)
}
"#
        }
        other => return Err(format!("unknown problem `{other}`")),
    };
    Ok(format!("{header}\n{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw_probe::probe_hardware;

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
        assert!(line.contains("arch="));
        assert!(line.contains("requires="));
        assert!(line.contains("author=@k2zoo"));

        let parsed = parse_or_infer_meta(Path::new("test.c"), &line, KernelTier::Systems);
        assert_eq!(parsed.target, meta.target);
        assert_eq!(parsed.arch, meta.arch);
        assert_eq!(parsed.requires, meta.requires);
        assert_eq!(parsed.author, "@k2zoo");
        assert!(parsed.validate(KernelTier::Systems, true).is_empty());
    }

    #[test]
    fn canonical_filename_format() {
        let hw = probe_hardware();
        let name = canonical_filename(&hw, KernelTier::Systems, TargetScope::Sku, "NEON Unroll-64!").unwrap();
        assert!(name.ends_with("__neon_unroll_64.c"));
        assert!(validate_kernel_filename(Path::new(&name), KernelTier::Systems).is_ok());
    }

    #[test]
    fn x86_isa_flag_mapping() {
        let req = vec!["avx512f".into(), "avx512bw".into(), "avx512vbmi2".into()];
        let flags = c_isa_flags("x86_64", &req, "linux");
        assert_eq!(flags, vec!["-mavx512f", "-mavx512bw", "-mavx512vbmi2"]);
    }
}
