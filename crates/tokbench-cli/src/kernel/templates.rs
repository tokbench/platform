use super::meta::KernelMeta;
use crate::error::{CliError, CliResult};

/// Pure compiling starter templates for Safe Rust kernels matching `core/safe_ffi/<problem>_bridge.rs`.
pub fn safe_rust_starter(problem: &str, meta: &KernelMeta) -> CliResult<String> {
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
            let dx = f32::from_le_bytes([
                x_bytes[xo],
                x_bytes[xo + 1],
                x_bytes[xo + 2],
                x_bytes[xo + 3],
            ]);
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
        other => return Err(CliError::new(format!("unknown problem `{other}`"))),
    };
    Ok(format!("{header}\n{body}"))
}
