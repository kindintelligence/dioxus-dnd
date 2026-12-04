//! The gallery example: its checked-in CSS covers every class its RSX
//! uses, and it shows every public non-desktop component.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

#[test]
fn gallery_checked_in_css_covers_all_rsx_class_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/gallery");
    let stylesheet = format!(
        "{}\n{}",
        std::fs::read_to_string(root.join("tailwind.css")).expect("read tailwind.css"),
        std::fs::read_to_string(root.join("ui.rs")).expect("read ui.rs"),
    );

    let mut rs_files = Vec::new();
    collect_rs_files(&root, &mut rs_files);
    assert!(!rs_files.is_empty(), "expected gallery .rs files");

    let exempt: HashSet<&str> =
        HashSet::from(["group", "dark", "light", "dnd-no-theme-transition"]);

    let mut missing = Vec::new();
    for file in rs_files {
        let src = std::fs::read_to_string(&file).expect("read gallery file");
        let rel = file.strip_prefix(&root).unwrap_or(&file).display();
        for class_lit in extract_class_literals(&src) {
            for tok in class_lit.split_whitespace() {
                if tok.contains('{')
                    || tok.contains('}')
                    || exempt.contains(tok)
                    || tok.starts_with("group/")
                {
                    continue;
                }
                let escaped = tailwind_escape_selector(tok);
                if !stylesheet.contains(&format!(".{escaped}"))
                    && !stylesheet.contains(&format!(".{tok}"))
                {
                    missing.push(format!("{rel}: `{tok}`"));
                }
            }
        }
    }

    assert!(
        missing.is_empty(),
        "gallery references CSS class tokens missing from examples/gallery/tailwind.css + ui.rs:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn gallery_covers_all_public_non_desktop_components_and_key_v4_apis() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");
    let gallery_dir = manifest_dir.join("examples/gallery");

    let mut src_files = Vec::new();
    collect_rs_files(&src_dir, &mut src_files);
    assert!(!src_files.is_empty(), "expected src .rs files");

    let mut required_symbols = BTreeSet::new();
    for file in src_files {
        let rel = file.strip_prefix(&src_dir).unwrap_or(&file);
        let is_desktop = rel.components().next()
            == Some(std::path::Component::Normal(std::ffi::OsStr::new(
                "desktop",
            )))
            || rel == Path::new("desktop.rs");
        if is_desktop
            || rel == Path::new("test.rs")
            || rel.file_name().and_then(|n| n.to_str()) == Some("tests.rs")
        {
            continue;
        }
        let src = std::fs::read_to_string(&file).expect("read src file");
        for name in extract_public_component_names(&src) {
            required_symbols.insert(name);
        }
    }
    for canary in ["Draggable", "SettleSlot", "SortableList", "SortableGrid"] {
        assert!(
            required_symbols.contains(canary),
            "component extractor missed `{canary}` (found: {required_symbols:?})"
        );
    }
    assert!(
        required_symbols.len() >= 30,
        "expected >= 30 public components in src/, found {}: {:?}",
        required_symbols.len(),
        required_symbols
    );

    for extra in [
        "bridge_drop_zone!",
        "use_draggable_attrs",
        "use_drop_zone_attrs",
        "CollisionDetector",
        "Direction::Rtl",
    ] {
        required_symbols.insert(extra.to_string());
    }

    let mut gallery_files = Vec::new();
    collect_rs_files(&gallery_dir, &mut gallery_files);
    let mut gallery_code = String::new();
    for file in gallery_files {
        let raw = std::fs::read_to_string(&file).expect("read gallery file");
        gallery_code.push_str(&strip_rust_comments_and_strings(&raw));
        gallery_code.push('\n');
    }

    let missing: Vec<String> = required_symbols
        .into_iter()
        .filter(|sym| !contains_rust_symbol(&gallery_code, sym))
        .collect();

    assert!(
        missing.is_empty(),
        "examples/gallery/ executable code is missing coverage for public dioxus-dnd API(s):\n  {}",
        missing.join("\n  ")
    );
}

fn contains_rust_symbol(code: &str, sym: &str) -> bool {
    let bytes = code.as_bytes();
    let mut offset = 0;
    while let Some(rel) = code[offset..].find(sym) {
        let start = offset + rel;
        let end = start + sym.len();
        let left_ok = start == 0 || !is_ident_char(bytes[start - 1]);
        let right_ok = sym.ends_with('!') || end == bytes.len() || !is_ident_char(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replaces Rust comments (`//`, nested `/* */`) and string literals (`"..."`,
/// `r#"..."#`, `b"..."`, `br#"..."#`) with spaces so structural scans never
/// match text inside docs, snippets, or string props.
fn strip_rust_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;

    while i < n {
        // Line comment.
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        // Nested block comment.
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < n && depth > 0 {
                if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                } else {
                    out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Raw string (`r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`).
        let raw_prefix = if (bytes[i] == b'b' || bytes[i] == b'c')
            && i + 1 < n
            && bytes[i + 1] == b'r'
            && (i == 0 || !is_ident_char(bytes[i - 1]))
        {
            Some(2usize)
        } else if bytes[i] == b'r' && (i == 0 || !is_ident_char(bytes[i - 1])) {
            Some(1usize)
        } else {
            None
        };
        if let Some(prefix_len) = raw_prefix {
            let mut j = i + prefix_len;
            let mut hashes = 0usize;
            while j < n && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < n && bytes[j] == b'"' {
                for _ in i..=j {
                    out.push(' ');
                }
                i = j + 1;
                while i < n {
                    if bytes[i] == b'"' {
                        let mut k = 0;
                        while k < hashes && i + 1 + k < n && bytes[i + 1 + k] == b'#' {
                            k += 1;
                        }
                        if k == hashes {
                            for _ in 0..=hashes {
                                out.push(' ');
                            }
                            i += 1 + hashes;
                            break;
                        }
                    }
                    out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
                continue;
            }
        }
        // Standard string literal (`"..."` or `b"..."`).
        if bytes[i] == b'"' {
            out.push(' ');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    out.push(' ');
                    out.push(if bytes[i + 1] == b'\n' { '\n' } else { ' ' });
                    i += 2;
                    continue;
                }
                let ch = bytes[i];
                out.push(if ch == b'\n' { '\n' } else { ' ' });
                i += 1;
                if ch == b'"' {
                    break;
                }
            }
            continue;
        }
        // Character literal (`'x'`, `'\n'`, `'\''`), avoiding lifetimes (`'a`, `'static`).
        if bytes[i] == b'\'' {
            if i + 2 < n && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                out.push_str("   ");
                i += 3;
                continue;
            }
            if i + 2 < n && bytes[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < n && bytes[j] != b'\'' && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < n && bytes[j] == b'\'' {
                    for _ in i..=j {
                        out.push(' ');
                    }
                    i = j + 1;
                    continue;
                }
            }
        }

        let ch = src[i..].chars().next().expect("valid utf8");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn extract_public_component_names(src: &str) -> Vec<String> {
    let cleaned = strip_rust_comments_and_strings(src);
    let bytes = cleaned.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;

    let mut saw_component = false;
    let mut saw_doc_hidden = false;
    let mut skip_cfg_test = false;

    while i < n {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }

        // Parse outer attribute `#[...]`, skipping inner `#![...]`.
        if bytes[i] == b'#' {
            if i + 1 < n && bytes[i + 1] == b'[' {
                let start = i + 2;
                let mut depth = 1usize;
                i += 2;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                let attr_body: String = cleaned[start..i.saturating_sub(1)]
                    .chars()
                    .filter(|c| !c.is_ascii_whitespace())
                    .collect();
                if attr_body == "cfg(test)" {
                    skip_cfg_test = true;
                } else if attr_body == "doc(hidden)" {
                    saw_doc_hidden = true;
                } else if is_component_attr(&attr_body) {
                    saw_component = true;
                }
                continue;
            }
            if i + 2 < n && bytes[i + 1] == b'!' && bytes[i + 2] == b'[' {
                let mut depth = 1usize;
                i += 3;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
        }

        // Skip only the item immediately annotated by `#[cfg(test)]`.
        if skip_cfg_test {
            skip_cfg_test = false;
            saw_component = false;
            saw_doc_hidden = false;
            while i < n && bytes[i] != b';' && bytes[i] != b'{' {
                i += 1;
            }
            if i < n && bytes[i] == b';' {
                i += 1;
            } else if i < n && bytes[i] == b'{' {
                let mut depth = 1usize;
                i += 1;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            continue;
        }

        if saw_component && !saw_doc_hidden {
            if let Some((name, next_i)) = parse_pub_fn_name(&cleaned, i) {
                out.push(name);
                i = next_i;
            }
        }
        saw_component = false;
        saw_doc_hidden = false;

        // Skip past current top-level item body (`{ ... }` or `;`).
        while i < n && bytes[i] != b';' && bytes[i] != b'{' {
            i += 1;
        }
        if i < n && bytes[i] == b';' {
            i += 1;
        } else if i < n && bytes[i] == b'{' {
            let mut depth = 1usize;
            i += 1;
            while i < n && depth > 0 {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
        }
    }

    out
}

fn is_component_attr(compact: &str) -> bool {
    let head = compact.split('(').next().unwrap_or(compact);
    matches!(
        head,
        "component" | "dioxus::prelude::component" | "::dioxus::prelude::component"
    )
}

fn parse_pub_fn_name(src: &str, start: usize) -> Option<(String, usize)> {
    let rest = &src[start..];
    let after_pub = rest.strip_prefix("pub")?;
    if !after_pub.starts_with(char::is_whitespace) {
        return None;
    }
    let after_ws = after_pub.trim_start();
    let after_fn = after_ws.strip_prefix("fn")?;
    if !after_fn.starts_with(char::is_whitespace) {
        return None;
    }
    let ident_start = after_fn.trim_start();
    let name: String = ident_start
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        return None;
    }
    let consumed = src.len() - ident_start.len() + name.len();
    Some((name, consumed))
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("read gallery directory");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    out.sort();
}

fn extract_class_literals(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some(idx) = trimmed.find("class:") {
            let after = trimmed[idx + "class:".len()..].trim_start();
            if let Some(lit) = first_string_literal(after) {
                out.push(lit);
            }
        }
    }
    out
}

fn first_string_literal(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('"')?;
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(&rest[..i]);
        }
        i += 1;
    }
    None
}

fn tailwind_escape_selector(tok: &str) -> String {
    let mut out = String::with_capacity(tok.len() + 8);
    for ch in tok.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('\\');
            out.push(ch);
        }
    }
    out
}
