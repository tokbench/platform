use super::isa::{classify_x86_microarch, slugify};
use core::arch::x86_64::{__cpuid, __cpuid_count};

pub struct X86Identity {
    pub vendor: String,
    pub brand: String,
    pub cache_line_bytes: u32,
    pub microarch_id: String,
    pub raw_id: String,
}

pub fn probe_cpuid() -> X86Identity {
    let leaf0 = unsafe { __cpuid(0) };
    let mut vbytes = [0u8; 12];
    vbytes[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
    vbytes[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
    vbytes[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
    let vendor_str = String::from_utf8_lossy(&vbytes).trim().to_string();

    let leaf1 = unsafe { __cpuid(1) };
    let stepping = leaf1.eax & 0xF;
    let base_model = (leaf1.eax >> 4) & 0xF;
    let base_family = (leaf1.eax >> 8) & 0xF;
    let ext_model = (leaf1.eax >> 16) & 0xF;
    let ext_family = (leaf1.eax >> 20) & 0xFF;

    let family = if base_family == 0xF {
        base_family + ext_family
    } else {
        base_family
    };
    let model = if base_family == 0x6 || base_family == 0xF {
        (ext_model << 4) | base_model
    } else {
        base_model
    };
    let clflush = ((leaf1.ebx >> 8) & 0xFF) * 8;
    let cache_line_bytes = if clflush >= 32 { clflush } else { 64 };

    let max_ext = unsafe { __cpuid(0x8000_0000) }.eax;
    let mut brand = String::new();
    if max_ext >= 0x8000_0004 {
        let mut bbytes = [0u8; 48];
        for (i, leaf_id) in [0x8000_0002u32, 0x8000_0003, 0x8000_0004].iter().enumerate() {
            let r = unsafe { __cpuid(*leaf_id) };
            let off = i * 16;
            bbytes[off..off + 4].copy_from_slice(&r.eax.to_le_bytes());
            bbytes[off + 4..off + 8].copy_from_slice(&r.ebx.to_le_bytes());
            bbytes[off + 8..off + 12].copy_from_slice(&r.ecx.to_le_bytes());
            bbytes[off + 12..off + 16].copy_from_slice(&r.edx.to_le_bytes());
        }
        brand = String::from_utf8_lossy(&bbytes)
            .trim_matches('\0')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }
    let _ = unsafe { __cpuid_count(7, 0) };

    let vendor = match vendor_str.as_str() {
        "GenuineIntel" => "intel".to_string(),
        "AuthenticAMD" => "amd".to_string(),
        other => slugify(other),
    };
    let microarch_id = classify_x86_microarch(&vendor, family, model);
    let raw_id = format!("cpuid:{vendor}:f{family:x}_m{model:x}_s{stepping:x}");
    X86Identity {
        vendor,
        brand,
        cache_line_bytes,
        microarch_id,
        raw_id,
    }
}

pub fn detect_isa_features() -> Vec<String> {
    let checks: &[(&str, bool)] = &[
        ("sse4_2", std::arch::is_x86_feature_detected!("sse4.2")),
        ("popcnt", std::arch::is_x86_feature_detected!("popcnt")),
        ("aes", std::arch::is_x86_feature_detected!("aes")),
        ("pclmulqdq", std::arch::is_x86_feature_detected!("pclmulqdq")),
        ("sha", std::arch::is_x86_feature_detected!("sha")),
        ("avx", std::arch::is_x86_feature_detected!("avx")),
        ("avx2", std::arch::is_x86_feature_detected!("avx2")),
        ("fma", std::arch::is_x86_feature_detected!("fma")),
        ("bmi1", std::arch::is_x86_feature_detected!("bmi1")),
        ("bmi2", std::arch::is_x86_feature_detected!("bmi2")),
        ("avx_vnni", std::arch::is_x86_feature_detected!("avxvnni")),
        ("avx512f", std::arch::is_x86_feature_detected!("avx512f")),
        ("avx512bw", std::arch::is_x86_feature_detected!("avx512bw")),
        ("avx512cd", std::arch::is_x86_feature_detected!("avx512cd")),
        ("avx512dq", std::arch::is_x86_feature_detected!("avx512dq")),
        ("avx512vl", std::arch::is_x86_feature_detected!("avx512vl")),
        ("avx512vnni", std::arch::is_x86_feature_detected!("avx512vnni")),
        ("avx512vbmi", std::arch::is_x86_feature_detected!("avx512vbmi")),
        ("avx512vbmi2", std::arch::is_x86_feature_detected!("avx512vbmi2")),
        ("avx512vpopcntdq", std::arch::is_x86_feature_detected!("avx512vpopcntdq")),
        ("avx512bf16", std::arch::is_x86_feature_detected!("avx512bf16")),
    ];
    checks
        .iter()
        .filter_map(|(name, ok)| ok.then(|| (*name).to_string()))
        .collect()
}
