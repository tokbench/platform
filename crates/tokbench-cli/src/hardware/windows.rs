use super::ProbeBuilder;
use std::ffi::{CStr, CString, c_char, c_void};

#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueA(
        hkey: isize,
        lp_sub_key: *const c_char,
        lp_value: *const c_char,
        dw_flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
const RRF_RT_REG_SZ: u32 = 0x0000_0002;

fn read_mem_gb() -> f64 {
    let mut st = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
    if ok != 0 && st.ull_total_phys > 0 {
        ((st.ull_total_phys as f64) / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0
    } else {
        0.0
    }
}

fn read_cpu_reg_string(value_name: &str) -> Option<String> {
    let sub = CString::new("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0").ok()?;
    let val = CString::new(value_name).ok()?;
    let mut buf = vec![0u8; 256];
    let mut len = buf.len() as u32;
    let rc = unsafe {
        RegGetValueA(
            HKEY_LOCAL_MACHINE,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut len,
        )
    };
    if rc != 0 || len == 0 {
        return None;
    }
    CStr::from_bytes_until_nul(&buf)
        .ok()
        .and_then(|c| c.to_str().ok())
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
}

fn classify_win_arm64(brand: &str, ident: &str) -> (String, String) {
    let hay = format!("{} {}", brand.to_ascii_lowercase(), ident.to_ascii_lowercase());
    if hay.contains("snapdragon") || hay.contains("oryon") || hay.contains("qualcomm") {
        ("qualcomm".into(), "qualcomm_oryon".into())
    } else if hay.contains("cobalt 100") || hay.contains("neoverse-n2") || hay.contains("neoverse n2") {
        ("arm".into(), "arm_neoverse_n2".into())
    } else if hay.contains("neoverse-v2") || hay.contains("neoverse v2") {
        ("arm".into(), "arm_neoverse_v2".into())
    } else if hay.contains("neoverse-n1") || hay.contains("neoverse n1") {
        ("arm".into(), "arm_neoverse_n1".into())
    } else if hay.contains("ampere") {
        ("ampere".into(), "ampere_one".into())
    } else if hay.contains("apple") {
        ("apple".into(), "apple_silicon_vm".into())
    } else {
        ("arm".into(), "generic_arm64".into())
    }
}

pub fn populate(b: &mut ProbeBuilder) {
    b.ram_gb = read_mem_gb();
    if let Some(brand) = read_cpu_reg_string("ProcessorNameString") {
        if b.cpu_model.starts_with("Unknown ") || b.cpu_model.is_empty() {
            b.cpu_model = brand;
        }
    }
    if b.arch == "arm64" {
        let ident = read_cpu_reg_string("Identifier").unwrap_or_default();
        let (v, uarch) = classify_win_arm64(&b.cpu_model, &ident);
        b.vendor = v;
        b.microarch_id = uarch;
        if b.cpu_id_raw.is_empty() {
            b.cpu_id_raw = if !ident.is_empty() {
                format!("win_arm64:{ident}")
            } else {
                "win_arm64".into()
            };
        }
    }
}
