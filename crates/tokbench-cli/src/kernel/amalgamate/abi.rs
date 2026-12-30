//! Dynamic ABI signature extraction from `problems/<id>/spec.json` and `core/tokbench_abi.h`.

use super::c_lexer::{
    Token, TokenKind, extract_declarator_ident, format_c_tokens_compact, lex_c11,
    skip_attr_in_slice, skip_balanced_in_slice,
};
use crate::error::{CliError, CliResult};
use crate::kernel::repo::KernelsRepo;
use std::fs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiSignature {
    pub fn_name: String,
    pub ret_type: String,
    pub params: String,
    pub call_args: String,
}

pub fn load_problem_abi_function(repo: &KernelsRepo, problem: &str) -> CliResult<String> {
    let sp = repo.spec_path(problem)?;
    let raw = fs::read_to_string(&sp)
        .map_err(|e| CliError::new(format!("read {}: {e}", sp.display())))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| CliError::new(format!("parse {}: {e}", sp.display())))?;
    val.get("abi_function")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CliError::new(format!(
                "missing `abi_function` field in `{}`",
                sp.display()
            ))
        })
}

pub fn parse_abi_signature(abi_header_src: &str, abi_fn: &str) -> CliResult<AbiSignature> {
    let tokens = lex_c11(abi_header_src);
    let mut sig_toks: Vec<Token> = Vec::new();
    let mut brace_depth = 0usize;
    let mut extern_c_depth: Option<usize> = None;

    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i];
        if !tok.is_significant() {
            i += 1;
            continue;
        }
        let txt = tok.text(abi_header_src);

        // Treat `extern "C" { ... }` transparently so prototypes inside remain top-level
        if extern_c_depth.is_none()
            && brace_depth == 0
            && txt == "extern"
            && let Some(brace_idx) = match_extern_c_open(abi_header_src, &tokens, i)
        {
            extern_c_depth = Some(brace_depth);
            i = brace_idx + 1;
            continue;
        }

        if txt == "{" {
            brace_depth += 1;
            let mut depth = 1usize;
            i += 1;
            while i < tokens.len() && depth > 0 {
                if tokens[i].is_significant() {
                    match tokens[i].text(abi_header_src) {
                        "{" => depth += 1,
                        "}" => depth -= 1,
                        _ => {}
                    }
                }
                i += 1;
            }
            brace_depth -= 1;
            if !sig_toks.is_empty() && sig_toks[0].text(abi_header_src) != "typedef" {
                sig_toks.clear();
            }
            continue;
        }

        if txt == "}" {
            if extern_c_depth == Some(brace_depth) {
                extern_c_depth = None;
                sig_toks.clear();
            }
            i += 1;
            continue;
        }

        if txt == ";" {
            if let Some(sig) = try_extract_abi_proto(abi_header_src, &sig_toks, abi_fn)? {
                return Ok(sig);
            }
            sig_toks.clear();
            i += 1;
            continue;
        }

        sig_toks.push(tok);
        i += 1;
    }

    Err(CliError::new(format!(
        "could not find ABI prototype for `{abi_fn}` in core/tokbench_abi.h"
    )))
}

pub(super) fn extract_abi_shared_defs(abi_header_src: &str) -> String {
    abi_header_src
        .lines()
        .filter(|ln| {
            !matches!(
                ln.trim(),
                "#ifndef TOKBENCH_ABI_H"
                    | "#define TOKBENCH_ABI_H"
                    | "#endif /* TOKBENCH_ABI_H */"
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn match_extern_c_open(src: &str, tokens: &[Token], start: usize) -> Option<usize> {
    let mut j = start + 1;
    while j < tokens.len() && !tokens[j].is_significant() {
        j += 1;
    }
    if j >= tokens.len() || tokens[j].kind != TokenKind::StringLit || tokens[j].text(src) != "\"C\""
    {
        return None;
    }
    j += 1;
    while j < tokens.len() && !tokens[j].is_significant() {
        j += 1;
    }
    (j < tokens.len() && tokens[j].text(src) == "{").then_some(j)
}

fn try_extract_abi_proto(
    src: &str,
    decl: &[Token],
    abi_fn: &str,
) -> CliResult<Option<AbiSignature>> {
    let fn_pos = decl.iter().enumerate().position(|(idx, t)| {
        t.kind == TokenKind::Ident
            && t.text(src) == abi_fn
            && idx + 1 < decl.len()
            && decl[idx + 1].text(src) == "("
    });
    let Some(fn_pos) = fn_pos else {
        return Ok(None);
    };

    let open_paren = fn_pos + 1;
    let close_paren_after = skip_balanced_in_slice(src, decl, open_paren, "(", ")");
    if close_paren_after <= open_paren + 1 {
        return Err(CliError::new(format!(
            "unbalanced parameter list for `{abi_fn}` in core/tokbench_abi.h"
        )));
    }
    let param_slice = &decl[open_paren + 1..close_paren_after - 1];

    let mut ret_toks = Vec::new();
    let mut idx = 0usize;
    while idx < fn_pos {
        if let Some(next) = skip_attr_in_slice(src, decl, idx) {
            idx = next;
            continue;
        }
        let t = decl[idx];
        if matches!(t.text(src), "PB_EXPORT" | "extern" | "static" | "inline") {
            idx += 1;
            continue;
        }
        ret_toks.push(t);
        idx += 1;
    }
    let ret_type = format_c_tokens_compact(src, &ret_toks);
    if ret_type.is_empty() {
        return Err(CliError::new(format!(
            "empty return type for `{abi_fn}` in core/tokbench_abi.h"
        )));
    }

    let params = format_c_tokens_compact(src, param_slice);

    let mut call_args = Vec::new();
    if !(param_slice.is_empty()
        || (param_slice.len() == 1 && param_slice[0].text(src) == "void"))
    {
        let mut pstart = 0usize;
        let mut depth = 0usize;
        for j in 0..=param_slice.len() {
            let at_end = j == param_slice.len();
            let is_comma = !at_end && depth == 0 && param_slice[j].text(src) == ",";
            if !at_end {
                match param_slice[j].text(src) {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            if at_end || is_comma {
                let p = &param_slice[pstart..j];
                let pname = extract_declarator_ident(src, p).ok_or_else(|| {
                    CliError::new(format!(
                        "could not extract parameter name from `{}` in `{abi_fn}`",
                        format_c_tokens_compact(src, p)
                    ))
                })?;
                call_args.push(pname);
                pstart = j + 1;
            }
        }
    }

    Ok(Some(AbiSignature {
        fn_name: abi_fn.to_string(),
        ret_type,
        params,
        call_args: call_args.join(", "),
    }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) const SAMPLE_ABI_H: &str = r#"
#ifndef TOKBENCH_ABI_H
#define TOKBENCH_ABI_H
#include <stddef.h>
#include <stdint.h>
#define PB_EXPORT
#ifdef __cplusplus
extern "C" {
#endif
PB_EXPORT size_t pb_varint_decode(
    const uint8_t *src,
    size_t src_len,
    uint64_t *dst,
    size_t count
);
PB_EXPORT size_t pb_u32_intersect(
    const uint32_t *a,
    size_t n,
    const uint32_t *b,
    size_t m,
    uint32_t *out
);
typedef struct { uint16_t d_f16; uint8_t qs[16]; } pb_q4_0_block_t;
typedef struct { float d; int8_t qs[32]; } pb_q8_0_block_t;
static inline float pb_fp16_to_fp32(uint16_t h) { return (float)h; }
PB_EXPORT void pb_q4_gemv(
    const pb_q4_0_block_t *weights,
    const pb_q8_0_block_t *x,
    float *y,
    size_t rows,
    size_t cols
);
PB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len);
#define PB_LZ4_ERR ((size_t)-1)
PB_EXPORT size_t pb_lz4_block_decode(
    const uint8_t *src,
    size_t src_len,
    uint8_t *dst,
    size_t dst_cap
);
#ifdef __cplusplus
}
#endif
#endif /* TOKBENCH_ABI_H */
"#;

    #[test]
    fn parse_abi_signature_extracts_all_spec_v1_signatures() {
        let s1 = parse_abi_signature(SAMPLE_ABI_H, "pb_varint_decode").unwrap();
        assert_eq!(s1.ret_type, "size_t");
        assert_eq!(
            s1.params,
            "const uint8_t *src, size_t src_len, uint64_t *dst, size_t count"
        );
        assert_eq!(s1.call_args, "src, src_len, dst, count");

        let s2 = parse_abi_signature(SAMPLE_ABI_H, "pb_u32_intersect").unwrap();
        assert_eq!(s2.ret_type, "size_t");
        assert_eq!(s2.call_args, "a, n, b, m, out");

        let s3 = parse_abi_signature(SAMPLE_ABI_H, "pb_q4_gemv").unwrap();
        assert_eq!(s3.ret_type, "void");
        assert_eq!(s3.call_args, "weights, x, y, rows, cols");

        let s4 = parse_abi_signature(SAMPLE_ABI_H, "pb_utf8_validate").unwrap();
        assert_eq!(s4.ret_type, "int");
        assert_eq!(s4.call_args, "src, len");

        let s5 = parse_abi_signature(SAMPLE_ABI_H, "pb_lz4_block_decode").unwrap();
        assert_eq!(s5.ret_type, "size_t");
        assert_eq!(s5.call_args, "src, src_len, dst, dst_cap");
    }
}
