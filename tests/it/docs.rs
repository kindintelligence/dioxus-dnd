//! Docs and `llms.txt` stay in step with the code: emitted `data-*`
//! attributes, testing helpers, prelude exports and API signatures.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

// --- Docs, styling, testing, pages.yml, and llms.txt parity ---------------

fn strip_rust_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut block_depth = 0usize;
    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
        } else {
            let ch = source[i..].chars().next().expect("valid utf-8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn slice_before_cfg_test_mod(source: &str) -> &str {
    let mut offset = 0usize;
    while let Some(pos) = source[offset..].find("#[cfg(test)]") {
        let abs = offset + pos;
        let after = source[abs + "#[cfg(test)]".len()..].trim_start();
        if after.starts_with("mod ") {
            return &source[..abs];
        }
        offset = abs + "#[cfg(test)]".len();
    }
    source
}

fn collect_src_data_attributes(dir: &Path, out: &mut BTreeSet<String>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read `{}`: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_src_data_attributes(&path, out);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) == Some("debug.rs") {
            continue;
        }
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read `{}`: {e}", path.display()));
        let stripped = strip_rust_comments(&raw);
        let non_test = slice_before_cfg_test_mod(&stripped);
        let bytes = non_test.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                let start = i + 1;
                i = start;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        let lit = &non_test[start..i];
                        if let Some(rest) = lit.strip_prefix("data-") {
                            if !rest.is_empty()
                                && rest.bytes().all(|b| {
                                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
                                })
                            {
                                out.insert(lit.to_string());
                            }
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
    }
}

/// Every name `src/lib.rs`'s `prelude` re-exports, whatever the enabled
/// features: cfg-gated `pub use`s count too.
fn parse_prelude_exports(lib_rs: &str) -> BTreeSet<String> {
    let file = syn::parse_file(lib_rs).expect("src/lib.rs parses");
    let (_, items) = file
        .items
        .iter()
        .find_map(|item| match item {
            syn::Item::Mod(module) if module.ident == "prelude" => module.content.as_ref(),
            _ => None,
        })
        .expect("src/lib.rs must define an inline `pub mod prelude`");
    let mut exports = BTreeSet::new();
    for item in items {
        if let syn::Item::Use(item) = item {
            collect_use_tree_exports(&item.tree, None, &mut exports);
        }
    }
    exports
}

fn collect_use_tree_exports(
    tree: &syn::UseTree,
    parent: Option<&syn::Ident>,
    out: &mut BTreeSet<String>,
) {
    match tree {
        syn::UseTree::Path(path) => collect_use_tree_exports(&path.tree, Some(&path.ident), out),
        syn::UseTree::Name(name) if name.ident == "self" => {
            out.extend(parent.map(ToString::to_string));
        }
        syn::UseTree::Name(name) => {
            out.insert(name.ident.to_string());
        }
        syn::UseTree::Rename(rename) if rename.rename != "_" => {
            out.insert(rename.rename.to_string());
        }
        syn::UseTree::Group(group) => {
            for tree in &group.items {
                collect_use_tree_exports(tree, parent, out);
            }
        }
        syn::UseTree::Rename(_) | syn::UseTree::Glob(_) => {}
    }
}

fn identifier_tokens(doc: &str) -> HashSet<&str> {
    let mut tokens = HashSet::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in doc.char_indices() {
        let is_ident = ch.is_ascii_alphanumeric() || ch == '_';
        match (start, is_ident) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                tokens.insert(&doc[s..idx]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        tokens.insert(&doc[s..]);
    }
    tokens
}

#[test]
fn styling_testing_pages_and_llms_docs_match_the_code() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut emitted_attrs = BTreeSet::new();
    collect_src_data_attributes(&src_dir, &mut emitted_attrs);
    assert!(
        emitted_attrs.len() >= 15,
        "expected >= 15 emitted data-* attributes in src/, got {:?}",
        emitted_attrs
    );
    assert!(emitted_attrs.contains("data-sort-content"));
    assert!(emitted_attrs.contains("data-sort-overlay"));

    let styling_md = include_str!("../../docs/concepts/styling.md");
    let undocumented_attrs: Vec<&str> = emitted_attrs
        .iter()
        .map(String::as_str)
        .filter(|attr| !styling_md.contains(attr))
        .collect();
    assert!(
        undocumented_attrs.is_empty(),
        "docs/concepts/styling.md is missing emitted data-* attribute(s): {undocumented_attrs:?}"
    );

    let concepts_testing = include_str!("../../docs/concepts/testing.md");
    for helper in [
        "place_by_label",
        "pick_up_keyboard",
        "simulate_sort",
        "assert_rendered_cleanly",
    ] {
        assert!(
            concepts_testing.contains(helper),
            "docs/concepts/testing.md must document `{helper}`"
        );
    }

    let api_testing = include_str!("../../docs/api/testing.md");
    assert!(
        !api_testing.contains("else snaps to the nearest within 48px")
            && !api_testing.contains("else snaps to closest acceptable zone within 48px")
            && (api_testing.contains("ReleasePolicy") || api_testing.contains("recovery_radius")),
        "docs/api/testing.md must document ReleasePolicy / recovery_radius rather than stale hardcoded 48px prose"
    );

    let api_multiselect = include_str!("../../docs/api/multiselect.md");
    assert!(
        api_multiselect.contains("apply_group_reorder_by"),
        "docs/api/multiselect.md must mention `apply_group_reorder_by`"
    );

    let concepts_boards = include_str!("../../docs/concepts/boards.md");
    assert!(
        !concepts_boards.contains('—'),
        "docs/concepts/boards.md must not contain an em dash (`—`)"
    );

    let pages_yml = include_str!("../../.github/workflows/pages.yml");
    assert!(
        pages_yml.contains("[ -d") || pages_yml.contains("[[ -d") || pages_yml.contains("test -d"),
        ".github/workflows/pages.yml must guard missing directories before running `find`"
    );

    let lib_rs = include_str!("../../src/lib.rs");
    let llms_txt = include_str!("../../llms.txt");
    let ref_start = llms_txt
        .find("## Module & Type Reference")
        .expect("llms.txt must have `## Module & Type Reference`");
    let ref_end = llms_txt[ref_start..]
        .find("## Canonical RSX Recipes")
        .map(|offset| ref_start + offset)
        .expect("llms.txt must have `## Canonical RSX Recipes`");
    let reference_section = &llms_txt[ref_start..ref_end];

    let exports = parse_prelude_exports(lib_rs);
    assert!(
        exports.len() >= 164,
        "expected >= 164 prelude exports in src/lib.rs, found {}",
        exports.len()
    );
    let ref_tokens = identifier_tokens(reference_section);
    let missing_ref: Vec<&str> = exports
        .iter()
        .map(String::as_str)
        .filter(|ident| !ref_tokens.contains(ident))
        .collect();
    assert!(
        missing_ref.is_empty(),
        "llms.txt `## Module & Type Reference` is missing {} prelude export(s): {missing_ref:?}",
        missing_ref.len()
    );
}

// --- Docs, llms.txt, and mailbox gallery parity -----------------------------

#[test]
fn llms_api_docs_and_mailbox_gallery_match_the_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |rel: &str| -> String {
        let path = root.join(rel);
        fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
    };

    let llms = read("llms.txt");
    let mailbox = read("examples/gallery/pages/mailbox.rs");
    let concepts_multiselect = read("docs/concepts/multiselect.md");
    let api_multiselect = read("docs/api/multiselect.md");
    let api_dnd = read("docs/api/drag-and-drop.md");
    let api_animation = read("docs/api/animation.md");
    let api_multiwindow = read("docs/api/multi-window.md");
    let api_core = read("docs/api/core.md");
    let api_sortable = read("docs/api/sortable-lists.md");
    let readme = read("README.md");

    let mut failures = Vec::new();

    if !llms.contains("with_tabindex(i64)") || llms.contains("with_tabindex(i32)") {
        failures.push(
            "llms.txt must document `with_tabindex(i64)` and must not contain `with_tabindex(i32)`"
                .to_string(),
        );
    }
    if !llms.contains("with_role(impl Into<Option<&'static str>>)")
        || llms.contains("with_role(impl Into<String>)")
    {
        failures.push(
            "llms.txt must document `with_role(impl Into<Option<&'static str>>)` and must not contain `with_role(impl Into<String>)`"
                .to_string(),
        );
    }
    if !llms.contains("merge_with_drop_zone") {
        failures.push("llms.txt must mention `merge_with_drop_zone`".to_string());
    }
    if !(llms.contains("ZoneRegistration::zone_id")
        || llms
            .lines()
            .any(|line| line.contains("ZoneRegistration") && line.contains("zone_id")))
    {
        failures
            .push("llms.txt must mention `ZoneRegistration::zone_id` / `zone_id()`".to_string());
    }
    if !(llms.contains("Rect::translate") || llms.contains("translate(")) {
        failures.push("llms.txt must mention `Rect::translate` / `translate(`".to_string());
    }
    if !(llms.contains("ScaleFactor::ratio") || llms.contains("ratio(")) {
        failures.push("llms.txt must mention `ScaleFactor::ratio` / `ratio(`".to_string());
    }
    if !llms.contains("rejected_locations") {
        failures.push("llms.txt must mention `rejected_locations`".to_string());
    }
    let llms_multi_hits: Vec<usize> = llms
        .match_indices("apply_group_reorder_by(")
        .map(|(pos, _)| pos)
        .collect();
    if llms_multi_hits.is_empty() {
        failures.push("llms.txt must mention the `apply_group_reorder_by` helper".to_string());
    } else if !llms_multi_hits
        .iter()
        .any(|&pos| slice_around(&llms, pos, 120, 320).contains("Eq + Hash"))
    {
        failures.push(
            "llms.txt must mention `Eq + Hash` near the batch-aware `apply_*` helpers".to_string(),
        );
    }

    if !mailbox.contains("data-dragging:") || mailbox.contains("[&_[data-dragging]]") {
        failures.push(
            "examples/gallery/pages/mailbox.rs must use `data-dragging:` and not `[&_[data-dragging]]`"
                .to_string(),
        );
    }

    if concepts_multiselect.contains("one div deeper") {
        failures.push(
            "docs/concepts/multiselect.md must not claim `data-dragging` is \"one div deeper\""
                .to_string(),
        );
    }
    if api_multiselect.contains("around `Draggable") {
        failures.push(
            "docs/api/multiselect.md must not describe `SelectableDraggable` as wrapping `around `Draggable``"
                .to_string(),
        );
    }

    match api_dnd.find("fn TableDropBody") {
        Some(start) => {
            let tail = &api_dnd[start..];
            let end = tail.find("```").unwrap_or(tail.len());
            let section = &tail[..end];
            if !section.contains("with_as_tag(ElementTag::Tr)")
                || !section.contains("merge_with_drop_zone")
            {
                failures.push(format!(
                    "docs/api/drag-and-drop.md `TableDropBody` example must use `with_as_tag(ElementTag::Tr)` and `merge_with_drop_zone`, got:\n{section}"
                ));
            }
        }
        None => failures
            .push("docs/api/drag-and-drop.md must contain the `TableDropBody` example".to_string()),
    }

    if !api_animation.contains("as_tag") {
        failures.push("docs/api/animation.md must mention `as_tag`".to_string());
    }

    if !api_multiwindow.contains("rejected_locations") {
        failures.push("docs/api/multi-window.md must mention `rejected_locations`".to_string());
    }

    if !(api_core.contains("Rect::translate") || api_core.contains("translate(")) {
        failures.push("docs/api/core.md must mention `translate` on `Rect`".to_string());
    }
    if !api_core.contains("PixelsRect") {
        failures.push("docs/api/core.md must mention `PixelsRect`".to_string());
    }
    if !(api_core.contains("ZoneRegistration::zone_id")
        || api_core
            .lines()
            .any(|line| line.contains("ZoneRegistration") && line.contains("zone_id")))
    {
        failures.push("docs/api/core.md must mention `zone_id` on `ZoneRegistration`".to_string());
    }
    if !(api_core.contains("ScaleFactor::ratio")
        || api_core.contains("ratio(")
        || api_core
            .lines()
            .any(|line| line.contains("| `ScaleFactor` |") && line.contains("`ratio`")))
    {
        failures.push("docs/api/core.md must mention `ratio` on `ScaleFactor`".to_string());
    }

    let sortable_multi_hits: Vec<usize> = api_sortable
        .match_indices("apply_group_reorder_by")
        .map(|(pos, _)| pos)
        .collect();
    if sortable_multi_hits.is_empty() {
        failures
            .push("docs/api/sortable-lists.md must mention `apply_group_reorder_by`".to_string());
    } else if !sortable_multi_hits
        .iter()
        .any(|&pos| slice_around(&api_sortable, pos, 120, 400).contains("Eq + Hash"))
    {
        failures.push(
            "docs/api/sortable-lists.md must mention `Eq + Hash` for the batch-aware `apply_*` helpers".to_string(),
        );
    }

    match readme
        .lines()
        .find(|line| line.contains("`data-rejected`") && line.starts_with('|'))
    {
        Some(line) => {
            if !line.contains("BridgeDropZone") {
                failures.push(format!(
                    "README.md `data-rejected` line must mention `BridgeDropZone`: {line}"
                ));
            }
        }
        None => failures.push("README.md must contain a `data-rejected` table row".to_string()),
    }

    assert!(
        failures.is_empty(),
        "docs/llms/gallery parity failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn llms_txt_documents_every_prelude_export() {
    let lib_rs = include_str!("../../src/lib.rs");
    let llms_txt = include_str!("../../llms.txt");

    let extracted = parse_prelude_exports(lib_rs);
    assert!(
        extracted.len() >= 164,
        "prelude parser extracted too few exports ({}); check src/lib.rs parsing",
        extracted.len()
    );

    // Sanity-check cfg-gated and macro exports are extracted regardless of feature flags.
    for required in [
        "MultiWindowProvider",
        "TypedDragSource",
        "TypedDrop",
        "TypedDropZone",
        "TypedPayloadError",
        "bridge_drop_zone",
    ] {
        assert!(
            extracted.contains(required),
            "prelude parser missed expected export `{required}`"
        );
    }

    // Generic helpers live only at their module paths, so a prelude glob
    // cannot clash with other crates' `transition`, `Step`, `cell_of`, ...
    for moved in [
        "apply_modifiers",
        "client_point",
        "element_point",
        "edge_of",
        "effective_effect",
        "rank_collisions",
        "screen_delta_to_world",
        "screen_to_world",
        "world_delta_to_screen",
        "world_to_screen",
        "transition",
        "transition_with",
        "Step",
        "GestureEffect",
        "GestureEvent",
        "GesturePhase",
        "Promotion",
        "BridgeGeometry",
        "WindowGeometry",
        "WindowRecord",
        "ZoneLocation",
        "ZoneCandidate",
        "Collision",
        "CollisionRequest",
        "FocusStamp",
        "SettleGeneration",
        "PointerId",
        "GlobalPoint",
        "ScaleFactor",
        "JoinedWindow",
        "use_joined_window",
        "edge_delta",
        "frame_delta",
        "displacement",
        "project_layout",
        "ItemTransform",
        "intent_from_offset",
        "target_depth_from_offset",
        "cell_of",
        "index_of",
        "GridCell",
    ] {
        assert!(
            !extracted.contains(moved),
            "`{moved}` belongs at its module path, not in the prelude"
        );
    }

    let ref_start = llms_txt
        .find("## Module & Type Reference")
        .expect("llms.txt must have `## Module & Type Reference`");
    let ref_end = llms_txt[ref_start..]
        .find("## Canonical RSX Recipes")
        .map(|offset| ref_start + offset)
        .expect("llms.txt must have `## Canonical RSX Recipes`");
    let reference_section = &llms_txt[ref_start..ref_end];

    let tokens = identifier_tokens(reference_section);
    let missing: Vec<&str> = extracted
        .iter()
        .map(String::as_str)
        .filter(|ident| !tokens.contains(ident))
        .collect();

    assert!(
        missing.is_empty(),
        "llms.txt `## Module & Type Reference` is missing {} prelude export(s): {missing:?}",
        missing.len()
    );
}

fn slice_around(text: &str, pos: usize, before: usize, after: usize) -> &str {
    let mut start = pos.saturating_sub(before);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (pos + after).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    &text[start..end]
}
