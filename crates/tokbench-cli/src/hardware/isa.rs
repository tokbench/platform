/// Pure, OS-independent architecture, ISA feature, and microarchitecture taxonomy.

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in s.to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

pub fn normalize_arch(arch: &str) -> String {
    match arch.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => "arm64".into(),
        "x86_64" | "amd64" | "x64" => "x86_64".into(),
        "any" | "generic" | "portable" => "any".into(),
        other => slugify(other),
    }
}

/// Normalize OS-specific ISA feature names (Apple `FEAT_*`, Linux `/proc/cpuinfo`, Rust target features)
/// into one canonical TokBench vocabulary.
pub fn normalize_isa_feature(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    let stripped = low.strip_prefix("feat_").unwrap_or(&low);
    match stripped {
        // ARM64 canonical features
        "asimd" | "advsimd" | "neon" => "neon".into(),
        "asimdhp" | "fphp" | "fp16" => "fp16".into(),
        "asimddp" | "dotprod" => "dotprod".into(),
        "i8mm" => "i8mm".into(),
        "bf16" => "bf16".into(),
        "sve" => "sve".into(),
        "sve2" => "sve2".into(),
        "sme" => "sme".into(),
        "sme2" => "sme2".into(),
        "crc32" => "crc32".into(),
        "aes" => "aes".into(),
        "pmull" => "pmull".into(),
        "sha2" | "sha256" => "sha2".into(),
        "sha3" => "sha3".into(),
        "sha512" => "sha512".into(),
        "atomics" | "lse" => "lse".into(),
        "rcpc" | "lrcpc" => "rcpc".into(),
        // x86_64 canonical features
        "sse4.2" | "sse4_2" | "sse42" => "sse4_2".into(),
        "avx" => "avx".into(),
        "avx2" => "avx2".into(),
        "fma" => "fma".into(),
        "bmi1" => "bmi1".into(),
        "bmi2" => "bmi2".into(),
        "popcnt" => "popcnt".into(),
        "pclmulqdq" => "pclmulqdq".into(),
        "sha" | "sha_ni" => "sha".into(),
        "avxvnni" | "avx_vnni" => "avx_vnni".into(),
        "avx512f" => "avx512f".into(),
        "avx512bw" => "avx512bw".into(),
        "avx512cd" => "avx512cd".into(),
        "avx512dq" => "avx512dq".into(),
        "avx512vl" => "avx512vl".into(),
        "avx512vnni" | "avx512_vnni" => "avx512vnni".into(),
        "avx512vbmi" | "avx512_vbmi" => "avx512vbmi".into(),
        "avx512vbmi2" | "avx512_vbmi2" => "avx512vbmi2".into(),
        "avx512vpopcntdq" | "avx512_vpopcntdq" => "avx512vpopcntdq".into(),
        "avx512bf16" | "avx512_bf16" => "avx512bf16".into(),
        other => slugify(other),
    }
}

pub fn infer_isa_family(arch: &str, feats: &[String]) -> String {
    let has = |k: &str| feats.iter().any(|f| f == k);
    match arch {
        "arm64" => {
            if has("sme2") || has("sme") {
                "arm64_sme".into()
            } else if has("sve2") {
                "arm64_sve2".into()
            } else if has("sve") {
                "arm64_sve".into()
            } else if has("i8mm") && has("dotprod") {
                "arm64_neon_dotprod_i8mm".into()
            } else if has("dotprod") {
                "arm64_neon_dotprod".into()
            } else {
                "arm64_neon".into()
            }
        }
        "x86_64" => {
            if has("avx512f")
                && has("avx512bw")
                && has("avx512vl")
                && has("avx512vbmi2")
                && has("avx512vnni")
            {
                "x86_avx512_vnni_vbmi2".into()
            } else if has("avx512f") && has("avx512vnni") {
                "x86_avx512_vnni".into()
            } else if has("avx512f") && has("avx512bw") {
                "x86_avx512".into()
            } else if has("avx2") && has("fma") && has("bmi2") {
                "x86_avx2_bmi2".into()
            } else if has("avx2") {
                "x86_avx2".into()
            } else if has("sse4_2") {
                "x86_sse4_2".into()
            } else {
                "x86_64_baseline".into()
            }
        }
        other => format!("generic_{other}"),
    }
}

/// Classify ARM64 MIDR_EL1 `(implementer, part)` into `(vendor, microarch_id, human_model)`.
#[allow(dead_code)]
pub fn classify_arm64_midr(implementer: u32, part: u32) -> (String, String, String) {
    match (implementer, part) {
        (0x41, 0xd0c) => ("arm".into(), "arm_neoverse_n1".into(), "ARM Neoverse N1".into()),
        (0x41, 0xd40) => ("arm".into(), "arm_neoverse_v1".into(), "ARM Neoverse V1".into()),
        (0x41, 0xd49) => ("arm".into(), "arm_neoverse_n2".into(), "ARM Neoverse N2".into()),
        (0x41, 0xd4f) => ("arm".into(), "arm_neoverse_v2".into(), "ARM Neoverse V2".into()),
        (0x41, 0xd8e) => ("arm".into(), "arm_neoverse_n3".into(), "ARM Neoverse N3".into()),
        (0x41, 0xd84) => ("arm".into(), "arm_neoverse_v3".into(), "ARM Neoverse V3".into()),
        (0x41, 0xd0b) => ("arm".into(), "arm_cortex_a76".into(), "ARM Cortex-A76".into()),
        (0x41, 0xd41) => ("arm".into(), "arm_cortex_a78".into(), "ARM Cortex-A78".into()),
        (0x41, 0xd44) => ("arm".into(), "arm_cortex_x1".into(), "ARM Cortex-X1".into()),
        (0x41, 0xd48) => ("arm".into(), "arm_cortex_x2".into(), "ARM Cortex-X2".into()),
        (0x41, 0xd4e) => ("arm".into(), "arm_cortex_x3".into(), "ARM Cortex-X3".into()),
        (0x41, 0xd82) => ("arm".into(), "arm_cortex_x4".into(), "ARM Cortex-X4".into()),
        (0x41, 0xd85) => ("arm".into(), "arm_cortex_x925".into(), "ARM Cortex-X925".into()),
        (0xc0, 0xac3 | 0xac4) => ("ampere".into(), "ampere_one".into(), "AmpereOne".into()),
        (0x51, 0x001) => ("qualcomm".into(), "qualcomm_oryon".into(), "Qualcomm Oryon".into()),
        (0x61, _) => (
            "apple".into(),
            format!("apple_part_{part:03x}"),
            format!("Apple Silicon (0x{part:03x})"),
        ),
        _ => (
            format!("arm_impl_{implementer:02x}"),
            format!("arm_{implementer:02x}_{part:03x}"),
            format!("ARM64 (impl=0x{implementer:02x}, part=0x{part:03x})"),
        ),
    }
}

/// Deterministic x86_64 CPUID `(vendor, family, model)` microarchitecture classifier.
#[allow(dead_code)]
pub fn classify_x86_microarch(vendor: &str, family: u32, model: u32) -> String {
    match vendor {
        "amd" => match family {
            0x1A => "amd_zen5".into(),
            0x19 => match model {
                0x10..=0x1F | 0x60..=0x7F | 0xA0..=0xAF => "amd_zen4".into(),
                _ => "amd_zen3".into(),
            },
            0x17 => match model {
                0x30..=0x7F | 0x90..=0x9F => "amd_zen2".into(),
                _ => "amd_zen1".into(),
            },
            _ => format!("amd_f{family:x}_m{model:x}"),
        },
        "intel" if family == 0x06 => match model {
            0xC5 | 0xC6 => "intel_arrow_lake".into(),
            0xBD => "intel_lunar_lake".into(),
            0xAA | 0xAC => "intel_meteor_lake".into(),
            0xB7 | 0xBA | 0xBF => "intel_raptor_lake".into(),
            0x97 | 0x9A => "intel_alder_lake".into(),
            0xAD | 0xAE => "intel_granite_rapids".into(),
            0xCF => "intel_emerald_rapids".into(),
            0x8F => "intel_sapphire_rapids".into(),
            0x6A | 0x6C | 0x7E => "intel_ice_lake".into(),
            0x8C | 0x8D => "intel_tiger_lake".into(),
            0xA7 => "intel_rocket_lake".into(),
            0x4E | 0x55 | 0x5E | 0x8E | 0x9E | 0xA5 | 0xA6 => "intel_skylake_family".into(),
            _ => format!("intel_f{family:x}_m{model:x}"),
        },
        _ => format!("{vendor}_f{family:x}_m{model:x}"),
    }
}
