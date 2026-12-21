//! Zero-dependency Rust source scanner for purity and error-mask enforcement.
//!
//! Strips comments, string/char literals, and only pure verification-only `#[cfg(test)]`
//! items while keeping production code after test blocks and `#[cfg(any(unix, test))]`
//! disjunctions visible to downstream checks.

/// Replaces comments and string/char literals with spaces while preserving newlines.
pub fn scrub_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        // Line comment `// ...`
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        // Nested block comment `/* ... */`
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                } else if bytes[i] == b'\n' {
                    out.push('\n');
                    i += 1;
                } else {
                    out.push(' ');
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal `r#"..."#` / `br#"..."#`
        if (bytes[i] == b'r' || (bytes[i] == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && !is_ident_before(bytes, i)
            && let Some(end) = match_raw_string(bytes, i)
        {
            push_masked_span(&mut out, &bytes[i..end]);
            i = end;
            continue;
        }
        // Regular string literal `"..."`
        if bytes[i] == b'"' {
            out.push(' ');
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    out.push_str("  ");
                    i += 2;
                } else if bytes[i] == b'"' {
                    out.push(' ');
                    i += 1;
                    break;
                } else if bytes[i] == b'\n' {
                    out.push('\n');
                    i += 1;
                } else {
                    out.push(' ');
                    i += 1;
                }
            }
            continue;
        }
        // Character literal `'x'` / `'\n'` (preserve lifetimes like `'a`)
        if bytes[i] == b'\''
            && let Some(end) = match_char_literal(bytes, i)
        {
            push_masked_span(&mut out, &bytes[i..end]);
            i = end;
            continue;
        }

        let ch = src[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Returns `[start, end)` byte spans of pure test-only `#[cfg(...)]` items in `scrubbed`.
pub fn cfg_test_byte_spans(scrubbed: &str) -> Vec<(usize, usize)> {
    let bytes = scrubbed.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0usize;

    while i < len {
        if bytes[i] == b'#'
            && i + 1 < len
            && bytes[i + 1] == b'['
            && let Some((attr_end, inner)) = parse_attr(scrubbed, i)
            && let Some(cfg_expr) = extract_cfg_expr(inner)
            && is_cfg_test_attr(cfg_expr)
        {
            let item_end = skip_attached_item(bytes, attr_end);
            spans.push((i, item_end));
            i = item_end;
            continue;
        }
        let ch = scrubbed[i..].chars().next().unwrap_or(' ');
        i += ch.len_utf8();
    }
    spans
}

/// Removes pure test-only `#[cfg(...)]` items from comment/string-scrubbed source while
/// retaining trailing production code and production disjunctions like `#[cfg(any(unix, test))]`.
pub fn strip_cfg_test_items(scrubbed: &str) -> String {
    let bytes = scrubbed.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut pos = 0usize;
    for (start, end) in cfg_test_byte_spans(scrubbed) {
        if start > pos {
            out.push_str(&scrubbed[pos..start]);
        }
        push_masked_span(&mut out, &bytes[start..end]);
        pos = end;
    }
    if pos < bytes.len() {
        out.push_str(&scrubbed[pos..]);
    }
    out
}

pub(crate) fn is_ident_before(bytes: &[u8], idx: usize) -> bool {
    idx > 0 && (bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_')
}

fn push_masked_span(out: &mut String, span: &[u8]) {
    for &b in span {
        if b == b'\n' {
            out.push('\n');
        } else {
            out.push(' ');
        }
    }
}

fn match_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + if bytes[start] == b'b' { 2 } else { 1 };
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'"' {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut k = j + 1;
            let mut matched = 0usize;
            while matched < hashes && k < bytes.len() && bytes[k] == b'#' {
                matched += 1;
                k += 1;
            }
            if matched == hashes {
                return Some(k);
            }
        }
        j += 1;
    }
    Some(bytes.len())
}

fn match_char_literal(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    if start + 2 >= len {
        return None;
    }
    if bytes[start + 1] == b'\\' {
        let mut j = start + 2;
        while j < len && bytes[j] != b'\n' {
            if bytes[j] == b'\'' && j > start + 2 {
                return Some(j + 1);
            }
            j += 1;
        }
        return None;
    }
    let ch = std::str::from_utf8(&bytes[start + 1..])
        .ok()?
        .chars()
        .next()?;
    let end = start + 1 + ch.len_utf8();
    if ch != '\n' && end < len && bytes[end] == b'\'' {
        Some(end + 1)
    } else {
        None
    }
}

fn parse_attr(src: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some((i + 1, &src[start + 2..i]));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn extract_cfg_expr(attr_inner: &str) -> Option<&str> {
    let trimmed = attr_inner.trim();
    trimmed.strip_prefix("cfg(")?.strip_suffix(')')
}

fn is_cfg_test_attr(expr: &str) -> bool {
    let compact: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    is_cfg_test_expr(&compact)
}

fn is_verification_disjunct(compact: &str) -> bool {
    matches!(compact, "test" | "kani") || is_cfg_test_expr(compact)
}

fn is_cfg_test_expr(compact: &str) -> bool {
    if compact == "test" {
        return true;
    }
    if let Some(inner) = compact
        .strip_prefix("all(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return split_top_level_args(inner)
            .into_iter()
            .any(is_cfg_test_expr);
    }
    if let Some(inner) = compact
        .strip_prefix("any(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_top_level_args(inner);
        return !args.is_empty()
            && args.iter().any(|a| is_cfg_test_expr(a))
            && args.into_iter().all(is_verification_disjunct);
    }
    false
}

fn split_top_level_args(inner: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let seg = inner[start..idx].trim();
                if !seg.is_empty() {
                    args.push(seg);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        args.push(tail);
    }
    args
}

fn skip_attached_item(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    loop {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        // Skip stacked attributes `#[...]` on the same test item.
        if i + 1 < len && bytes[i] == b'#' && bytes[i + 1] == b'[' {
            let mut depth = 0usize;
            i += 1;
            while i < len {
                match bytes[i] {
                    b'[' => depth += 1,
                    b']' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        break;
    }

    let mut brace_depth = 0usize;
    while i < len {
        match bytes[i] {
            b'{' => brace_depth += 1,
            b'}' if brace_depth > 0 => {
                brace_depth -= 1;
                if brace_depth == 0 {
                    return i + 1;
                }
            }
            b';' if brace_depth == 0 => return i + 1,
            _ => {}
        }
        i += 1;
    }
    len
}
