//! Top-level C11 declaration analyzer and lossless token-stream namespacer.
//!
//! Isolates a kernel variant for embedding into an amalgamated single-header TU:
//! - Strips `// tokbench-meta:` and `#include "tokbench_abi.h"`.
//! - Namespaces all file-scope (`brace_depth == 0`) functions, variables, typedefs,
//!   struct/union/enum tags, and enum constants while protecting comments, string/char
//!   literals, and `.`/`->` member accesses (including designated initializers).
//! - Rewrites internal symbol references inside `#define` macro bodies and emits `#undef`
//!   for all variant-local macros (upper and lower case).
//! - Enforces `static` linkage, strips `PB_EXPORT`, injects `TOKBENCH_TARGET_ATTR` on x86_64
//!   helpers/entry point when missing, and renames the ABI entry point to `variant_sym`.

use super::c_lexer::{
    DefineInfo, PROTECTED_MACROS, PreprocKind, Token, TokenKind, classify_preprocessor,
    extract_declarator_ident, is_c_keyword_or_abi_ident, lex_c11, strip_trailing_attrs_len,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct RewritePlan {
    remove_tokens: HashSet<usize>,
    insert_before: HashMap<usize, String>,
    insert_after: HashMap<usize, String>,
    internal_syms: HashSet<String>,
    defined_macros: Vec<String>,
    define_infos: HashMap<usize, DefineInfo>,
}

pub fn namespace_kernel_source(
    src: &str,
    abi_fn: &str,
    variant_sym: &str,
    prefix: &str,
    target_attr: &str,
) -> String {
    let normalized;
    let src = if src.contains('\r') {
        normalized = src.replace("\r\n", "\n");
        &normalized
    } else {
        src
    };
    let tokens = lex_c11(src);
    let mut plan = RewritePlan::default();
    let mut target_attr_macros: HashSet<String> = HashSet::new();
    let mut defined_macro_set: HashSet<String> = HashSet::new();

    collect_preprocessor_info(
        src,
        &tokens,
        &mut plan,
        &mut target_attr_macros,
        &mut defined_macro_set,
    );
    analyze_top_level_decls(
        src,
        &tokens,
        abi_fn,
        target_attr,
        &target_attr_macros,
        &defined_macro_set,
        &mut plan,
    );

    plan.internal_syms.remove(abi_fn);
    for m in &defined_macro_set {
        plan.internal_syms.remove(m);
    }

    reconstruct_source(src, &tokens, &plan, abi_fn, variant_sym, prefix)
}

fn collect_preprocessor_info(
    src: &str,
    tokens: &[Token],
    plan: &mut RewritePlan,
    target_attr_macros: &mut HashSet<String>,
    defined_macro_set: &mut HashSet<String>,
) {
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            TokenKind::LineComment => {
                let st = tok.text(src).trim();
                if st.starts_with("// tokbench-meta:") || st.starts_with("//tokbench-meta:") {
                    plan.remove_tokens.insert(idx);
                }
            }
            TokenKind::Preprocessor => match classify_preprocessor(tok.text(src)) {
                PreprocKind::IncludeAbi => {
                    plan.remove_tokens.insert(idx);
                }
                PreprocKind::Define(info) => {
                    if !PROTECTED_MACROS.contains(&info.name.as_str())
                        && defined_macro_set.insert(info.name.clone())
                    {
                        plan.defined_macros.push(info.name.clone());
                    }
                    if info.mentions_target {
                        target_attr_macros.insert(info.name.clone());
                    }
                    plan.define_infos.insert(idx, info);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn analyze_top_level_decls(
    src: &str,
    tokens: &[Token],
    abi_fn: &str,
    target_attr: &str,
    target_attr_macros: &HashSet<String>,
    defined_macro_set: &HashSet<String>,
    plan: &mut RewritePlan,
) {
    let mut brace_depth = 0usize;
    let mut cond_stack: Vec<usize> = Vec::new();
    let mut cur_decl: Vec<(usize, Token)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = tokens[i];
        if tok.kind == TokenKind::Preprocessor {
            match classify_preprocessor(tok.text(src)) {
                PreprocKind::IfOpen => cond_stack.push(brace_depth),
                PreprocKind::IfBranch => {
                    if let Some(&saved) = cond_stack.last() {
                        brace_depth = saved;
                        if brace_depth == 0 {
                            cur_decl.clear();
                        }
                    }
                }
                PreprocKind::IfClose => {
                    let _ = cond_stack.pop();
                }
                _ => {}
            }
            i += 1;
            continue;
        }
        if !tok.is_significant() {
            i += 1;
            continue;
        }

        let txt = tok.text(src);
        if brace_depth > 0 {
            if txt == "{" {
                brace_depth += 1;
            } else if txt == "}" {
                brace_depth -= 1;
            }
            i += 1;
            continue;
        }

        if txt == "{" {
            let open_brace = i;
            let after_close = find_matching_brace_end(src, tokens, i);
            let close_brace = after_close.saturating_sub(1);
            let decl_slice: Vec<Token> = cur_decl.iter().map(|&(_, t)| t).collect();

            if has_top_level_eq(src, &decl_slice) {
                // Variable/array initializer `{ ... }`: keep collecting until `;`
                i = after_close;
                continue;
            }

            if let Some((tag_kind, tag_name)) = trailing_tag_header(src, &decl_slice) {
                if let Some(tag) = tag_name
                    && !tag.starts_with("__")
                    && !is_c_keyword_or_abi_ident(&tag)
                {
                    plan.internal_syms.insert(tag);
                }
                if tag_kind == "enum" {
                    collect_enum_constants(
                        src,
                        tokens,
                        open_brace,
                        close_brace,
                        &mut plan.internal_syms,
                    );
                }
                // Keep collecting post-brace declarators (e.g. `} pb_vmeta_t;`) until `;`
                i = after_close;
                continue;
            }

            if let Some(fn_rel) = find_function_name_rel(src, &decl_slice) {
                record_function_decl(
                    src,
                    &cur_decl,
                    &decl_slice,
                    fn_rel,
                    abi_fn,
                    target_attr,
                    target_attr_macros,
                    defined_macro_set,
                    plan,
                );
                cur_decl.clear();
            }
            i = after_close;
            continue;
        }

        if txt == ";" {
            if !cur_decl.is_empty() {
                let decl_slice: Vec<Token> = cur_decl.iter().map(|&(_, t)| t).collect();
                analyze_semicolon_decl(
                    src,
                    &cur_decl,
                    &decl_slice,
                    abi_fn,
                    target_attr,
                    target_attr_macros,
                    defined_macro_set,
                    plan,
                );
                cur_decl.clear();
            }
            i += 1;
            continue;
        }

        cur_decl.push((i, tok));
        i += 1;
    }
}

fn find_matching_brace_end(src: &str, tokens: &[Token], open_idx: usize) -> usize {
    let mut depth = 1usize;
    let mut j = open_idx + 1;
    while j < tokens.len() && depth > 0 {
        if tokens[j].is_significant() {
            match tokens[j].text(src) {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
        }
        j += 1;
    }
    j
}

fn has_top_level_eq(src: &str, decl_slice: &[Token]) -> bool {
    let mut pd = 0usize;
    let mut bd = 0usize;
    for t in decl_slice {
        match t.text(src) {
            "(" => pd += 1,
            ")" => pd = pd.saturating_sub(1),
            "[" => bd += 1,
            "]" => bd = bd.saturating_sub(1),
            "=" if pd == 0 && bd == 0 => return true,
            _ => {}
        }
    }
    false
}

fn trailing_tag_header<'a>(src: &'a str, decl: &[Token]) -> Option<(&'a str, Option<String>)> {
    if decl.is_empty() {
        return None;
    }
    let eff_end = strip_trailing_attrs_len(src, decl);
    if eff_end == 0 {
        return None;
    }
    let last = decl[eff_end - 1].text(src);
    if matches!(last, "struct" | "union" | "enum") {
        return Some((last, None));
    }
    if decl[eff_end - 1].kind == TokenKind::Ident && eff_end >= 2 {
        let before_tag = strip_trailing_attrs_len(src, &decl[..eff_end - 1]);
        if before_tag >= 1 {
            let kw = decl[before_tag - 1].text(src);
            if matches!(kw, "struct" | "union" | "enum") {
                return Some((kw, Some(last.to_string())));
            }
        }
    }
    None
}

fn find_function_name_rel(src: &str, decl_toks: &[Token]) -> Option<usize> {
    if decl_toks.is_empty() || decl_toks[0].text(src) == "typedef" || has_top_level_eq(src, decl_toks)
    {
        return None;
    }

    let eff_end = strip_trailing_attrs_len(src, decl_toks);
    if eff_end < 3 || decl_toks[eff_end - 1].text(src) != ")" {
        return None;
    }

    let mut depth = 1usize;
    let mut open_p = eff_end - 1;
    while open_p > 0 && depth > 0 {
        open_p -= 1;
        match decl_toks[open_p].text(src) {
            ")" => depth += 1,
            "(" => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 || open_p == 0 {
        return None;
    }

    let name_end = strip_trailing_attrs_len(src, &decl_toks[..open_p]);
    if name_end == 0 {
        return None;
    }
    let cand = name_end - 1;
    if decl_toks[cand].kind == TokenKind::Ident
        && !is_c_keyword_or_abi_ident(decl_toks[cand].text(src))
    {
        Some(cand)
    } else {
        None
    }
}

fn collect_enum_constants(
    src: &str,
    tokens: &[Token],
    open_brace_idx: usize,
    close_brace_idx: usize,
    out: &mut HashSet<String>,
) {
    let mut expect_ident = true;
    let mut depth = 0usize;
    let mut idx = open_brace_idx + 1;
    while idx < close_brace_idx {
        let t = tokens[idx];
        if !t.is_significant() {
            idx += 1;
            continue;
        }
        let s = t.text(src);
        match s {
            "(" | "[" | "{" => {
                depth += 1;
                expect_ident = false;
            }
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
            }
            "," if depth == 0 => {
                expect_ident = true;
            }
            "=" if depth == 0 => {
                expect_ident = false;
            }
            _ if depth == 0 && expect_ident && t.kind == TokenKind::Ident => {
                if !s.starts_with("__") && !is_c_keyword_or_abi_ident(s) {
                    out.insert(s.to_string());
                }
                expect_ident = false;
            }
            _ => {}
        }
        idx += 1;
    }
}

fn collect_declarator_names(src: &str, slice: &[Token], out: &mut HashSet<String>) {
    let mut start = 0usize;
    let mut pdepth = 0usize;
    let mut bdepth = 0usize;
    let mut cdepth = 0usize;

    for i in 0..=slice.len() {
        let at_end = i == slice.len();
        let is_comma =
            !at_end && pdepth == 0 && bdepth == 0 && cdepth == 0 && slice[i].text(src) == ",";
        if !at_end {
            match slice[i].text(src) {
                "(" => pdepth += 1,
                ")" => pdepth = pdepth.saturating_sub(1),
                "[" => bdepth += 1,
                "]" => bdepth = bdepth.saturating_sub(1),
                "{" => cdepth += 1,
                "}" => cdepth = cdepth.saturating_sub(1),
                _ => {}
            }
        }
        if at_end || is_comma {
            let item = &slice[start..i];
            let mut eq_pos = item.len();
            let mut pd = 0usize;
            let mut bd = 0usize;
            let mut cd = 0usize;
            for (k, t) in item.iter().enumerate() {
                match t.text(src) {
                    "(" => pd += 1,
                    ")" => pd = pd.saturating_sub(1),
                    "[" => bd += 1,
                    "]" => bd = bd.saturating_sub(1),
                    "{" => cd += 1,
                    "}" => cd = cd.saturating_sub(1),
                    "=" if pd == 0 && bd == 0 && cd == 0 => {
                        eq_pos = k;
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(name) = extract_declarator_ident(src, &item[..eq_pos])
                && !name.starts_with("__")
                && !is_c_keyword_or_abi_ident(&name)
            {
                out.insert(name);
            }
            start = i + 1;
        }
    }
}

fn decl_has_target_attr(
    src: &str,
    decl_toks: &[Token],
    target_attr_macros: &HashSet<String>,
) -> bool {
    for (idx, t) in decl_toks.iter().enumerate() {
        if t.kind != TokenKind::Ident {
            continue;
        }
        let s = t.text(src);
        if target_attr_macros.contains(s) || s == "TOKBENCH_TARGET_ATTR" {
            return true;
        }
        if s == "target" && idx + 1 < decl_toks.len() && decl_toks[idx + 1].text(src) == "(" {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn record_function_decl(
    src: &str,
    cur_decl: &[(usize, Token)],
    decl_slice: &[Token],
    fn_rel: usize,
    abi_fn: &str,
    target_attr: &str,
    target_attr_macros: &HashSet<String>,
    defined_macro_set: &HashSet<String>,
    plan: &mut RewritePlan,
) {
    let fn_name = decl_slice[fn_rel].text(src);
    if fn_name != abi_fn
        && !fn_name.starts_with("__")
        && !is_c_keyword_or_abi_ident(fn_name)
        && !defined_macro_set.contains(fn_name)
    {
        plan.internal_syms.insert(fn_name.to_string());
    }

    let mut first_kept_rel: Option<usize> = None;
    let mut has_static = false;
    let mut last_storage_spec_rel: Option<usize> = None;

    for (rel, &(tok_idx, tok)) in cur_decl[..fn_rel].iter().enumerate() {
        let s = tok.text(src);
        if s == "PB_EXPORT" {
            plan.remove_tokens.insert(tok_idx);
            continue;
        }
        if first_kept_rel.is_none() {
            first_kept_rel = Some(rel);
        }
        if s == "static" {
            has_static = true;
            last_storage_spec_rel = Some(rel);
        } else if matches!(s, "inline" | "__inline" | "__inline__")
            && (last_storage_spec_rel.is_some() || first_kept_rel == Some(rel))
        {
            last_storage_spec_rel = Some(rel);
        }
    }

    let need_target =
        !target_attr.is_empty() && !decl_has_target_attr(src, decl_slice, target_attr_macros);
    let anchor_idx = cur_decl[first_kept_rel.unwrap_or(fn_rel)].0;

    if !has_static {
        if need_target {
            plan.insert_before
                .entry(anchor_idx)
                .or_default()
                .push_str(&format!("static {target_attr} "));
        } else {
            plan.insert_before
                .entry(anchor_idx)
                .or_default()
                .push_str("static ");
        }
    } else if need_target {
        if let Some(spec_rel) = last_storage_spec_rel {
            let spec_idx = cur_decl[spec_rel].0;
            plan.insert_after
                .entry(spec_idx)
                .or_default()
                .push_str(&format!(" {target_attr}"));
        } else {
            plan.insert_before
                .entry(anchor_idx)
                .or_default()
                .push_str(&format!("{target_attr} "));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn analyze_semicolon_decl(
    src: &str,
    cur_decl: &[(usize, Token)],
    decl_slice: &[Token],
    abi_fn: &str,
    target_attr: &str,
    target_attr_macros: &HashSet<String>,
    defined_macro_set: &HashSet<String>,
    plan: &mut RewritePlan,
) {
    if decl_slice[0].text(src) == "typedef" {
        collect_declarator_names(src, &decl_slice[1..], &mut plan.internal_syms);
        return;
    }

    if let Some(fn_rel) = find_function_name_rel(src, decl_slice) {
        record_function_decl(
            src,
            cur_decl,
            decl_slice,
            fn_rel,
            abi_fn,
            target_attr,
            target_attr_macros,
            defined_macro_set,
            plan,
        );
        return;
    }

    if let Some((_, tag_opt)) = trailing_tag_header(src, decl_slice) {
        if let Some(tag) = tag_opt
            && !tag.starts_with("__")
            && !is_c_keyword_or_abi_ident(&tag)
        {
            plan.internal_syms.insert(tag);
        }
        return;
    }

    let has_static = decl_slice.iter().any(|t| t.text(src) == "static");
    let has_extern = decl_slice.iter().any(|t| t.text(src) == "extern");
    let prev_count = plan.internal_syms.len();
    collect_declarator_names(src, decl_slice, &mut plan.internal_syms);
    if !has_static && !has_extern && plan.internal_syms.len() > prev_count {
        let first_idx = cur_decl[0].0;
        plan.insert_before
            .entry(first_idx)
            .or_default()
            .push_str("static ");
    }
}

fn reconstruct_source(
    src: &str,
    tokens: &[Token],
    plan: &RewritePlan,
    abi_fn: &str,
    variant_sym: &str,
    prefix: &str,
) -> String {
    let mut out = String::with_capacity(src.len() + src.len() / 8 + 128);
    let mut prev_sig: Option<&str> = None;

    for (idx, tok) in tokens.iter().enumerate() {
        if plan.remove_tokens.contains(&idx) {
            continue;
        }
        if let Some(ins) = plan.insert_before.get(&idx) {
            out.push_str(ins);
        }

        match tok.kind {
            TokenKind::Ident => {
                let txt = tok.text(src);
                let is_member = matches!(prev_sig, Some(".") | Some("->"));
                if !is_member && txt == abi_fn {
                    out.push_str(variant_sym);
                } else if !is_member && plan.internal_syms.contains(txt) {
                    out.push_str(prefix);
                    out.push_str(txt);
                } else {
                    out.push_str(txt);
                }
                prev_sig = Some(txt);
            }
            TokenKind::Preprocessor => {
                if let Some(info) = plan.define_infos.get(&idx) {
                    let full = tok.text(src);
                    out.push_str(&full[..info.body_rel_start]);
                    out.push_str(&rewrite_macro_body(
                        &full[info.body_rel_start..],
                        &info.params,
                        abi_fn,
                        variant_sym,
                        prefix,
                        &plan.internal_syms,
                    ));
                } else {
                    out.push_str(tok.text(src));
                }
            }
            TokenKind::Whitespace | TokenKind::LineComment | TokenKind::BlockComment => {
                out.push_str(tok.text(src));
            }
            _ => {
                let txt = tok.text(src);
                out.push_str(txt);
                prev_sig = Some(txt);
            }
        }

        if let Some(ins) = plan.insert_after.get(&idx) {
            out.push_str(ins);
        }
    }

    let mut trimmed = out.trim().to_string();
    if !plan.defined_macros.is_empty() {
        trimmed.push('\n');
        for m in &plan.defined_macros {
            trimmed.push_str("#undef ");
            trimmed.push_str(m);
            trimmed.push('\n');
        }
        trimmed = trimmed.trim_end().to_string();
    }
    trimmed
}

fn rewrite_macro_body(
    body: &str,
    macro_params: &HashSet<String>,
    abi_fn: &str,
    variant_sym: &str,
    prefix: &str,
    internal_syms: &HashSet<String>,
) -> String {
    let toks = lex_c11(body);
    let mut out = String::with_capacity(body.len() + 16);
    let mut prev_sig: Option<&str> = None;

    for tok in &toks {
        match tok.kind {
            TokenKind::Ident => {
                let txt = tok.text(body);
                let is_member = matches!(prev_sig, Some(".") | Some("->"));
                if !is_member && !macro_params.contains(txt) {
                    if txt == abi_fn {
                        out.push_str(variant_sym);
                    } else if internal_syms.contains(txt) {
                        out.push_str(prefix);
                        out.push_str(txt);
                    } else {
                        out.push_str(txt);
                    }
                } else {
                    out.push_str(txt);
                }
                prev_sig = Some(txt);
            }
            TokenKind::Whitespace | TokenKind::LineComment | TokenKind::BlockComment => {
                out.push_str(tok.text(body));
            }
            _ => {
                let txt = tok.text(body);
                out.push_str(txt);
                prev_sig = Some(txt);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_handles_attributes_alignas_typedef_struct_enum_and_lowercase_macros() {
        let src = r#"// tokbench-meta: target=sku:test arch=arm64 requires=neon tier=systems model=m author=@a
#include "tokbench_abi.h"

#define likely(x) __builtin_expect(!!(x), 1)
#define lookup_tbl(i) (ALIGNED_LUT[(i)])
#define MAX_SLAB 512u

enum MyMode {
    MODE_DENSE = 0,
    MODE_SPARSE = 1
};

typedef struct StreamState {
    size_t count;
    enum MyMode mode;
} stream_state_t;

static const uint8_t __attribute__((aligned(64))) ALIGNED_LUT[4] = {1, 2, 3, 4};

static __attribute__((noinline)) size_t helper_noinline(const stream_state_t *st, size_t x);

static __attribute__((noinline)) size_t helper_noinline(const stream_state_t *st, size_t x) {
    if (likely(st->mode == MODE_DENSE)) {
        return st->count + lookup_tbl(x & 3u);
    }
    return MODE_SPARSE;
}

PB_EXPORT int pb_utf8_validate(const uint8_t *src, size_t len) {
    stream_state_t st = { .count = len, .mode = MODE_DENSE };
    return (int)(helper_noinline(&st, src ? src[0] : 0) > 0 && MAX_SLAB > 0);
}
"#;
        let out = namespace_kernel_source(
            src,
            "pb_utf8_validate",
            "pb_utf8_validate__arm64_neon",
            "tb_utf8_0_",
            "",
        );

        assert!(!out.contains("tokbench-meta:"));
        assert!(!out.contains("#include \"tokbench_abi.h\""));
        assert!(!out.contains("PB_EXPORT"));
        assert!(out.contains("enum tb_utf8_0_MyMode"));
        assert!(out.contains("tb_utf8_0_MODE_DENSE"));
        assert!(out.contains("tb_utf8_0_MODE_SPARSE"));
        assert!(out.contains("typedef struct tb_utf8_0_StreamState"));
        assert!(out.contains("} tb_utf8_0_stream_state_t;"));
        assert!(out.contains("tb_utf8_0_ALIGNED_LUT[4]"));
        assert!(out.contains("tb_utf8_0_helper_noinline("));
        assert!(out.contains("#define lookup_tbl(i) (tb_utf8_0_ALIGNED_LUT[(i)])"));
        assert!(out.contains("static int pb_utf8_validate__arm64_neon("));
        assert!(out.contains("#undef likely"));
        assert!(out.contains("#undef lookup_tbl"));
        assert!(out.contains("#undef MAX_SLAB"));
    }

    #[test]
    fn namespace_preserves_comments_strings_and_member_accesses() {
        let src = r#"// tokbench-meta: target=generic arch=any requires=none tier=systems model=m author=@a
#include "tokbench_abi.h"

typedef struct {
    size_t helper;
} box_t;

static inline size_t helper(const box_t *p) {
    /* helper must stay untouched in comment and "helper" string */
    const char *msg = "helper";
    box_t local = { .helper = p->helper };
    return local.helper + (msg[0] == 'h');
}

int pb_utf8_validate(const uint8_t *src, size_t len) {
    box_t b = { .helper = len };
    return (int)(helper(&b) + (src != 0));
}
"#;
        let out = namespace_kernel_source(
            src,
            "pb_utf8_validate",
            "pb_utf8_validate__generic",
            "tb_p_0_",
            "",
        );

        assert!(out.contains("static inline size_t tb_p_0_helper("));
        assert!(out.contains("tb_p_0_helper(&b)"));
        assert!(out.contains("/* helper must stay untouched in comment and \"helper\" string */"));
        assert!(out.contains("const char *msg = \"helper\";"));
        assert!(out.contains("p->helper"));
        assert!(out.contains("local.helper"));
        assert!(out.contains("{ .helper = len }"));
        assert!(!out.contains(".tb_p_0_helper"));
        assert!(!out.contains("->tb_p_0_helper"));
    }

    #[test]
    fn namespace_injects_target_attr_for_x86_helpers_without_duplicating_existing_attr() {
        let src = r#"// tokbench-meta: target=isa:x86_avx2 arch=x86_64 requires=avx2 tier=systems model=m author=@a
#include "tokbench_abi.h"

#define PB_MY_AVX2 __attribute__((target("avx2")))

static inline int plain_helper(int x) { return x + 1; }
static inline PB_MY_AVX2 int already_attr_helper(int x) { return x + 2; }
int pb_utf8_validate(const uint8_t *src, size_t len) {
    return plain_helper((int)len) + already_attr_helper(src != 0);
}
"#;
        let out = namespace_kernel_source(
            src,
            "pb_utf8_validate",
            "pb_utf8_validate__x86_64_avx2",
            "tb_u_0_",
            "TOKBENCH_TARGET_ATTR(\"avx2\")",
        );

        assert!(out.contains("static inline TOKBENCH_TARGET_ATTR(\"avx2\") int tb_u_0_plain_helper"));
        assert!(out.contains("static inline PB_MY_AVX2 int tb_u_0_already_attr_helper"));
        assert!(!out.contains("TOKBENCH_TARGET_ATTR(\"avx2\") PB_MY_AVX2"));
        assert!(
            out.contains("static TOKBENCH_TARGET_ATTR(\"avx2\") int pb_utf8_validate__x86_64_avx2")
        );
        assert!(out.contains("#undef PB_MY_AVX2"));
    }

    #[test]
    fn namespace_normalizes_crlf_to_lf_for_cross_platform_determinism() {
        let lf = "// tokbench-meta: target=generic arch=any requires=none tier=systems model=m author=@a\n#include \"tokbench_abi.h\"\nstatic inline int helper(int x) {\n    return x + 1;\n}\nint pb_utf8_validate(const uint8_t *src, size_t len) {\n    return helper((int)len) + (src != 0);\n}\n";
        let crlf = lf.replace('\n', "\r\n");

        let out_lf = namespace_kernel_source(
            lf,
            "pb_utf8_validate",
            "pb_utf8_validate__generic",
            "tb_u_0_",
            "",
        );
        let out_crlf = namespace_kernel_source(
            &crlf,
            "pb_utf8_validate",
            "pb_utf8_validate__generic",
            "tb_u_0_",
            "",
        );
        assert!(!out_crlf.contains('\r'), "output must use canonical LF");
        assert_eq!(out_lf, out_crlf);
    }
}
