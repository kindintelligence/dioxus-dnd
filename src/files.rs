#![doc = include_str!("../docs/api/file-drops.md")]

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use dioxus::core::AttributeValue;
use dioxus::html::{FileData, HasFileData};
use dioxus::prelude::*;

use crate::a11y::is_activation_key;
use crate::core::components::TagContentModel;
use crate::core::{client_point, element_point, ElementTag, Point};
use crate::external::HoverDepth;

// Root-scoped counter so SSR and client hydration produce matching IDs.
#[derive(Clone, Default)]
struct FileInputIds(Rc<Cell<usize>>);

fn next_file_input_id() -> String {
    let ids = try_consume_context::<FileInputIds>()
        .unwrap_or_else(|| dioxus::core::provide_root_context(FileInputIds::default()));
    let id = ids.0.get();
    ids.0.set(id.wrapping_add(1));
    format!("dioxus-dnd-file-input-{id}")
}

/// How a [`FileDrop`] was initiated.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum FileDropOrigin {
    /// Files dropped onto the zone via pointer drag-and-drop.
    Drop {
        /// Pointer position in client (viewport) coordinates.
        client: Point,
        /// Pointer position relative to the drop zone element.
        element: Point,
    },
    /// Files selected through the native file picker dialog.
    Picker,
}

/// A batch of dropped or selected files plus how they were provided.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct FileDrop {
    pub files: Vec<FileData>,
    pub origin: FileDropOrigin,
}

impl fmt::Debug for FileDrop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file_names: Vec<String> = self.files.iter().map(FileData::name).collect();
        f.debug_struct("FileDrop")
            .field("files", &file_names)
            .field("origin", &self.origin)
            .finish()
    }
}

impl FileDrop {
    /// Construct a [`FileDrop`] from a batch of files and its origin.
    #[must_use]
    pub const fn new(files: Vec<FileData>, origin: FileDropOrigin) -> Self {
        Self { files, origin }
    }

    /// Pointer position in client coordinates when dropped, or `None` for picker selections.
    #[must_use]
    pub const fn client(&self) -> Option<Point> {
        match self.origin {
            FileDropOrigin::Drop { client, .. } => Some(client),
            FileDropOrigin::Picker => None,
        }
    }

    /// Pointer position relative to the drop zone when dropped, or `None` for picker selections.
    #[must_use]
    pub const fn element(&self) -> Option<Point> {
        match self.origin {
            FileDropOrigin::Drop { element, .. } => Some(element),
            FileDropOrigin::Picker => None,
        }
    }
}

/// Why a file was rejected by a [`FileFilter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileRejection {
    /// Extension not in the allow-list.
    Extension,
    /// MIME type not in the allow-list.
    ContentType,
    /// Larger than `max_size` bytes.
    TooLarge,
    /// Batch exceeded `max_files`; this file was over the limit.
    TooMany,
}

impl fmt::Display for FileRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Extension => f.write_str("file extension is not allowed"),
            Self::ContentType => f.write_str("file content type is not allowed"),
            Self::TooLarge => f.write_str("file exceeds maximum allowed size"),
            Self::TooMany => f.write_str("too many files in batch"),
        }
    }
}

impl std::error::Error for FileRejection {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MimePattern {
    Any,
    TypeWildcard(String),
    AnySuffix(String),
    TypeSuffix { ty: String, suffix: String },
    Exact { ty: String, subtype: String },
    Invalid,
}

impl MimePattern {
    #[must_use]
    fn parse(raw: &str) -> Self {
        let normalized = normalize_content_type(raw);
        let Some((ty, subtype)) = split_content_type(&normalized) else {
            return Self::Invalid;
        };
        if ty == "*" && subtype == "*" {
            return Self::Any;
        }
        if ty == "*" {
            if let Some(suffix) = subtype.strip_prefix("*+") {
                if !suffix.is_empty() && !suffix.contains('*') && !suffix.contains('+') {
                    return Self::AnySuffix(suffix.to_string());
                }
            }
            return Self::Invalid;
        }
        if ty.contains('*') {
            return Self::Invalid;
        }
        if subtype == "*" {
            return Self::TypeWildcard(ty.to_string());
        }
        if let Some(suffix) = subtype.strip_prefix("*+") {
            if !suffix.is_empty() && !suffix.contains('*') && !suffix.contains('+') {
                return Self::TypeSuffix {
                    ty: ty.to_string(),
                    suffix: suffix.to_string(),
                };
            }
            return Self::Invalid;
        }
        if subtype.contains('*') {
            return Self::Invalid;
        }
        Self::Exact {
            ty: ty.to_string(),
            subtype: subtype.to_string(),
        }
    }

    #[must_use]
    fn matches(&self, actual_type: &str, actual_subtype: &str) -> bool {
        match self {
            Self::Any => true,
            Self::TypeWildcard(ty) => ty == actual_type,
            Self::AnySuffix(suffix) => {
                actual_subtype
                    .rsplit_once('+')
                    .is_some_and(|(prefix, actual_suffix)| {
                        !prefix.is_empty() && actual_suffix == suffix
                    })
            }
            Self::TypeSuffix { ty, suffix } => {
                ty == actual_type
                    && actual_subtype
                        .rsplit_once('+')
                        .is_some_and(|(prefix, actual_suffix)| {
                            !prefix.is_empty() && actual_suffix == suffix
                        })
            }
            Self::Exact { ty, subtype } => ty == actual_type && subtype == actual_subtype,
            Self::Invalid => false,
        }
    }

    #[must_use]
    const fn is_unrepresentable_matching_wildcard(&self) -> bool {
        matches!(
            self,
            Self::Any | Self::AnySuffix(_) | Self::TypeSuffix { .. }
        )
    }

    #[must_use]
    fn picker_token(&self) -> Option<String> {
        match self {
            Self::TypeWildcard(ty) => Some(format!("{ty}/*")),
            Self::Exact { ty, subtype } => Some(format!("{ty}/{subtype}")),
            Self::Any | Self::AnySuffix(_) | Self::TypeSuffix { .. } | Self::Invalid => None,
        }
    }
}

/// Declarative acceptance rules for dropped or picker-selected files.
///
/// **Advisory, not a security boundary:** browser-reported name, MIME type, and
/// size are attacker-controllable. Validate actual file bytes server-side or via
/// content sniffing before trusting uploaded files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileFilter {
    extensions: Option<Vec<String>>,
    content_types: Option<Vec<MimePattern>>,
    max_size: Option<u64>,
    max_files: Option<usize>,
}

impl FileFilter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Allow only these extensions (case-insensitive, leading dot optional).
    ///
    /// Supplying a non-empty list whose entries all normalize to blank (e.g.
    /// `[""]` or `["..."]`) restricts the filter to match nothing rather than
    /// silently failing open; pass an empty iterator to clear the rule.
    #[must_use]
    pub fn extensions<I, S>(mut self, exts: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut had_input = false;
        let parsed: Vec<String> = exts
            .into_iter()
            .inspect(|_| had_input = true)
            .map(|s| normalize_extension(&s.into()))
            .filter(|s| !s.is_empty())
            .collect();
        self.extensions = had_input.then_some(parsed);
        self
    }

    /// Allow only these MIME types.
    ///
    /// Supported patterns:
    ///
    /// - exact types: `"application/pdf"`
    /// - top-level wildcards: `"image/*"`
    /// - all typed files: `"*/*"`
    /// - structured suffix wildcards: `"application/*+json"` and `"*/*+json"`
    ///
    /// Supplying a non-empty list whose entries all normalize to blank (e.g.
    /// `[""]`) restricts the filter to match nothing rather than silently
    /// failing open; pass an empty iterator to clear the rule.
    #[must_use]
    pub fn content_types<I, S>(mut self, types: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut had_input = false;
        let parsed: Vec<MimePattern> = types
            .into_iter()
            .inspect(|_| had_input = true)
            .map(|s| MimePattern::parse(&s.into()))
            .filter(|pattern| !matches!(pattern, MimePattern::Invalid))
            .collect();
        self.content_types = had_input.then_some(parsed);
        self
    }

    /// Reject files larger than this many bytes.
    #[must_use]
    pub const fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    /// Accept at most this many files per incoming batch.
    #[must_use]
    pub const fn max_files(mut self, n: usize) -> Self {
        self.max_files = Some(n);
        self
    }

    /// Check a single file against the rules (ignores `max_files`).
    pub fn check(&self, file: &FileData) -> Result<(), FileRejection> {
        if let Some(extensions) = &self.extensions {
            // ASCII-lowercase to match normalize_extension; `len > ext.len() + 1`
            // rejects bare dotfiles like `.png` with no stem.
            let name = file.name().to_ascii_lowercase();
            let ok = extensions.iter().any(|ext| {
                name.len() > ext.len() + 1
                    && name
                        .strip_suffix(ext.as_str())
                        .is_some_and(|stem| stem.ends_with('.'))
            });
            if !ok {
                return Err(FileRejection::Extension);
            }
        }
        if let Some(content_types) = &self.content_types {
            let normalized = file
                .content_type()
                .map(|s| normalize_content_type(&s))
                .unwrap_or_default();
            let ok = split_content_type(&normalized).is_some_and(|(ty, subtype)| {
                content_types
                    .iter()
                    .any(|pattern| pattern.matches(ty, subtype))
            });
            if !ok {
                return Err(FileRejection::ContentType);
            }
        }
        if let Some(max) = self.max_size {
            if file.size() > max {
                return Err(FileRejection::TooLarge);
            }
        }
        Ok(())
    }

    /// Split a batch into `(accepted, rejected)` applying every rule.
    #[must_use]
    pub fn partition(
        &self,
        files: Vec<FileData>,
    ) -> (Vec<FileData>, Vec<(FileData, FileRejection)>) {
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        for file in files {
            if let Some(max) = self.max_files {
                if ok.len() >= max {
                    bad.push((file, FileRejection::TooMany));
                    continue;
                }
            }
            match self.check(&file) {
                Ok(()) => ok.push(file),
                Err(why) => bad.push((file, why)),
            }
        }
        (ok, bad)
    }

    /// Advisory HTML `accept` attribute for the native picker (still filtered by `partition`).
    /// Emits only extensions when set because HTML `accept` ORs tokens while `check` ANDs them;
    /// returns `None` if an unrepresentable wildcard (`*/*`, `*+suffix`) would hide valid files
    /// or if an extension restriction normalized to empty.
    #[must_use]
    fn picker_accept(&self) -> Option<String> {
        if let Some(extensions) = &self.extensions {
            if extensions.is_empty() {
                return None;
            }
            let hints = extensions
                .iter()
                .map(|extension| format!(".{extension}"))
                .collect::<Vec<_>>();
            return Some(hints.join(","));
        }

        let content_types = self.content_types.as_ref()?;
        if content_types
            .iter()
            .any(MimePattern::is_unrepresentable_matching_wildcard)
        {
            return None;
        }

        let mut hints = Vec::new();
        for pattern in content_types {
            let Some(token) = pattern.picker_token() else {
                continue;
            };
            if !hints.contains(&token) {
                hints.push(token);
            }
        }

        (!hints.is_empty()).then(|| hints.join(","))
    }
}

#[must_use]
fn normalize_extension(ext: &str) -> String {
    ext.trim().trim_start_matches('.').to_ascii_lowercase()
}

#[must_use]
fn normalize_content_type(content_type: &str) -> String {
    content_type
        .split_once(';')
        .map(|(base, _)| base)
        .unwrap_or(content_type)
        .trim()
        .to_ascii_lowercase()
}

#[must_use]
fn split_content_type(content_type: &str) -> Option<(&str, &str)> {
    let (ty, subtype) = content_type.split_once('/')?;
    if ty.is_empty() || subtype.is_empty() || subtype.contains('/') {
        return None;
    }
    Some((ty, subtype))
}

fn deliver_files(
    files: Vec<FileData>,
    filter: Option<&FileFilter>,
    on_files: &EventHandler<FileDrop>,
    on_rejected: Option<&EventHandler<Vec<(FileData, FileRejection)>>>,
    origin: FileDropOrigin,
) {
    if files.is_empty() {
        return;
    }
    let (accepted, rejected) = match filter {
        Some(filter) => filter.partition(files),
        None => (files, Vec::new()),
    };
    if !rejected.is_empty() {
        if let Some(handler) = on_rejected {
            handler.call(rejected);
        }
    }
    if !accepted.is_empty() {
        on_files.call(FileDrop::new(accepted, origin));
    }
}

pub(crate) fn update_hover_depth(
    mut depth: Signal<HoverDepth>,
    on_hover: Option<&EventHandler<bool>>,
    transition: impl FnOnce(&mut HoverDepth) -> Option<bool>,
) {
    let mut next = *depth.peek();
    let hover = transition(&mut next);
    if *depth.peek() != next {
        depth.set(next);
    }
    if let Some(hover) = hover {
        if let Some(handler) = on_hover {
            handler.call(hover);
        }
    }
}

/// Drop zone and click-to-open native file picker for OS files (no `DndProvider` required).
///
/// Sets `data-over="true"` while hovered and `data-disabled="true"` when disabled
/// (both absent otherwise).
#[component]
pub fn FileDropZone(
    /// Acceptance rules; everything is accepted when omitted.
    #[props(default)]
    filter: Option<FileFilter>,
    /// Fired with accepted dropped or selected files (if at least one passed).
    on_files: EventHandler<FileDrop>,
    /// Fired with rejected dropped or selected files, if any.
    #[props(default)]
    on_rejected: Option<EventHandler<Vec<(FileData, FileRejection)>>>,
    /// Fired with `true` when a drag hovers the zone, `false` when it leaves.
    #[props(default)]
    on_hover: Option<EventHandler<bool>>,
    /// Allow selecting more than one file in the native picker.
    #[props(default = true)]
    multiple: bool,
    /// Disable picker activation and native file input.
    #[props(default)]
    disabled: bool,
    /// Accessible name for the keyboard-focusable drop zone.
    #[props(default = "Choose or drop files".to_string())]
    label: String,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let depth = use_signal(HoverDepth::default);
    let latest_on_hover = use_hook(|| Rc::new(Cell::new(on_hover)));
    latest_on_hover.set(on_hover);
    use_effect(use_reactive!(|disabled| {
        let handler = latest_on_hover.get();
        update_hover_depth(depth, handler.as_ref(), |d| d.disable(disabled));
    }));
    let input_id = use_hook(next_file_input_id);
    let picker_input_id = input_id.clone();
    let picker_accept = filter.as_ref().and_then(FileFilter::picker_accept);
    let picker_filter = filter.clone();
    let picker_on_files = on_files;
    let picker_on_rejected = on_rejected;
    let open_picker = use_callback(move |_: ()| {
        if disabled {
            return;
        }
        // Clear input value so re-selecting the same file still fires onchange.
        let script = format!(
            "const input = document.getElementById({picker_input_id:?}); \
             if (input) {{ input.value = ''; input.click(); }}"
        );
        let _ = dioxus::document::eval(&script);
    });
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "data-over",
            "data-disabled",
            "role",
            "tabindex",
            "aria-label",
            "aria-disabled",
            "onclick",
            "onkeydown",
            "ondragover",
            "ondragenter",
            "ondragleave",
            "ondrop",
        ],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 12);
    merged_attrs.push(Attribute::new(
        "aria-disabled",
        AttributeValue::Bool(disabled),
        None,
        false,
    ));
    merged_attrs.push(Attribute::new("aria-label", label, None, false));
    if disabled {
        merged_attrs.push(Attribute::new("data-disabled", "true", None, false));
    }
    if !disabled && depth().is_over() {
        merged_attrs.push(Attribute::new("data-over", "true", None, false));
    }
    merged_attrs.push(crate::core::components::event_attr(
        "onclick",
        move |_: MouseEvent| open_picker.call(()),
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragenter",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), |d| d.enter(disabled));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragleave",
        move |_: DragEvent| {
            update_hover_depth(depth, on_hover.as_ref(), |d| d.leave(disabled));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragover",
        move |evt: DragEvent| {
            // Without preventDefault, the browser opens the dropped file instead of firing ondrop.
            evt.prevent_default();
            if disabled {
                evt.data_transfer().set_drop_effect("none");
            }
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondrop",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), HoverDepth::drop_reset);
            if disabled {
                return;
            }
            deliver_files(
                evt.files(),
                filter.as_ref(),
                &on_files,
                on_rejected.as_ref(),
                FileDropOrigin::Drop {
                    client: client_point(&evt),
                    element: element_point(&evt),
                },
            );
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onkeydown",
        move |event: KeyboardEvent| {
            if disabled {
                return;
            }
            if is_activation_key(&event.key()) {
                event.prevent_default();
                if !event.is_auto_repeating() {
                    open_picker.call(());
                }
            }
        },
    ));
    merged_attrs.push(Attribute::new("role", "button", None, false));
    merged_attrs.push(Attribute::new(
        "tabindex",
        AttributeValue::Int(if disabled { -1 } else { 0 }),
        None,
        false,
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    let file_input = rsx! {
        input {
            id: input_id,
            type: "file",
            accept: picker_accept,
            multiple,
            disabled,
            hidden: true,
            // Stop programmatic input.click() from bubbling back into the zone's onclick.
            onclick: move |evt: MouseEvent| evt.stop_propagation(),
            onchange: move |evt: FormEvent| {
                if disabled {
                    return;
                }
                deliver_files(
                    evt.files(),
                    picker_filter.as_ref(),
                    &picker_on_files,
                    picker_on_rejected.as_ref(),
                    FileDropOrigin::Picker,
                );
            },
        }
    };
    let wrapped_input = match as_tag.content_model() {
        TagContentModel::Flow => file_input,
        TagContentModel::List => rsx! {
            li { hidden: true, {file_input} }
        },
        TagContentModel::Table => rsx! {
            tfoot { hidden: true, tr { hidden: true, td { hidden: true, {file_input} } } }
        },
        TagContentModel::TableRow => rsx! {
            td { hidden: true, {file_input} }
        },
        TagContentModel::TableBody => rsx! {
            tr { hidden: true, td { hidden: true, {file_input} } }
        },
    };

    crate::core::components::render_element_tag!(
        as_tag,
        ..merged_attrs,
        {children}
        {wrapped_input}
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::html::NativeFileData;
    use std::path::PathBuf;
    use std::pin::Pin;

    struct MockFile {
        name: &'static str,
        size: u64,
        content_type: Option<&'static str>,
    }

    impl NativeFileData for MockFile {
        fn name(&self) -> String {
            self.name.to_string()
        }
        fn size(&self) -> u64 {
            self.size
        }
        fn last_modified(&self) -> u64 {
            0
        }
        fn path(&self) -> PathBuf {
            PathBuf::new()
        }
        fn content_type(&self) -> Option<String> {
            self.content_type.map(str::to_string)
        }
        fn read_bytes(
            &self,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<bytes::Bytes, dioxus::CapturedError>>>>
        {
            Box::pin(std::future::ready(Ok(bytes::Bytes::new())))
        }
        fn byte_stream(
            &self,
        ) -> Pin<
            Box<
                dyn futures_util::Stream<Item = Result<bytes::Bytes, dioxus::CapturedError>>
                    + Send
                    + 'static,
            >,
        > {
            Box::pin(futures_util::stream::empty())
        }
        fn read_string(
            &self,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<String, dioxus::CapturedError>>>>
        {
            Box::pin(std::future::ready(Ok(String::new())))
        }
        fn inner(&self) -> &dyn std::any::Any {
            self
        }
    }

    fn file(name: &'static str, size: u64, ct: Option<&'static str>) -> FileData {
        FileData::new(MockFile {
            name,
            size,
            content_type: ct,
        })
    }

    #[test]
    fn extension_filter_is_case_insensitive() {
        let f = FileFilter::new().extensions(["png", ".JPG", " gif "]);
        assert!(f.check(&file("Photo.PNG", 10, None)).is_ok());
        assert!(f.check(&file("photo.jpg", 10, None)).is_ok());
        assert!(f.check(&file("clip.GIF", 10, None)).is_ok());
        assert_eq!(
            f.check(&file("notes.txt", 10, None)),
            Err(FileRejection::Extension)
        );
        assert_eq!(
            f.check(&file("png.txt", 10, None)),
            Err(FileRejection::Extension)
        );
    }

    #[test]
    fn content_type_wildcards() {
        let f = FileFilter::new().content_types(["image/*", "application/pdf"]);
        assert!(f.check(&file("a", 1, Some("image/webp"))).is_ok());
        assert!(f.check(&file("b", 1, Some("application/pdf"))).is_ok());
        assert_eq!(
            f.check(&file("c", 1, Some("text/plain"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(
            f.check(&file("d", 1, None)),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn content_type_wildcards_match_whole_type_only() {
        let f = FileFilter::new().content_types(["image/*"]);
        assert!(f.check(&file("a", 1, Some("image/svg+xml"))).is_ok());
        assert_eq!(
            f.check(&file("b", 1, Some("imageevil/png"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(
            f.check(&file("c", 1, Some("application/image"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(
            f.check(&file("d", 1, Some("image/png/extra"))),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn content_type_matching_normalizes_case_whitespace_and_parameters() {
        let f = FileFilter::new().content_types([" Application/PDF ", "text/plain"]);
        assert!(f.check(&file("a", 1, Some("application/pdf"))).is_ok());
        assert!(f
            .check(&file("b", 1, Some("TEXT/PLAIN; charset=utf-8")))
            .is_ok());
    }

    #[test]
    fn content_type_all_wildcard_accepts_any_typed_file() {
        let f = FileFilter::new().content_types(["*/*"]);
        assert!(f.check(&file("a", 1, Some("image/png"))).is_ok());
        assert!(f
            .check(&file("b", 1, Some("application/octet-stream")))
            .is_ok());
        assert_eq!(
            f.check(&file("c", 1, None)),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn content_type_structured_suffix_wildcards() {
        let app_json = FileFilter::new().content_types(["application/*+json"]);
        assert!(app_json
            .check(&file("a", 1, Some("application/ld+json")))
            .is_ok());
        assert!(app_json
            .check(&file("b", 1, Some("application/vnd.api+json")))
            .is_ok());
        assert_eq!(
            app_json.check(&file("c", 1, Some("text/ld+json"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(
            app_json.check(&file("d", 1, Some("application/json"))),
            Err(FileRejection::ContentType)
        );

        let any_json = FileFilter::new().content_types(["*/*+json"]);
        assert!(any_json
            .check(&file("e", 1, Some("application/problem+json")))
            .is_ok());
        assert!(any_json
            .check(&file("f", 1, Some("model/gltf+json")))
            .is_ok());
        assert_eq!(
            any_json.check(&file("g", 1, Some("application/json"))),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn malformed_content_type_patterns_do_not_match() {
        let f = FileFilter::new().content_types(["image", "image/", "/png", "image/png/extra"]);
        assert_eq!(
            f.check(&file("a", 1, Some("image/png"))),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn unsupported_subtype_only_wildcard_does_not_match() {
        let f = FileFilter::new().content_types(["*/json"]);
        assert_eq!(
            f.check(&file("a", 1, Some("application/json"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(
            f.check(&file("b", 1, Some("text/json"))),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn size_limit() {
        let f = FileFilter::new().max_size(100);
        assert!(f.check(&file("ok", 100, None)).is_ok());
        assert_eq!(
            f.check(&file("big", 101, None)),
            Err(FileRejection::TooLarge)
        );
    }

    #[test]
    fn partition_applies_count_after_other_rules() {
        let f = FileFilter::new().extensions(["png"]).max_files(2);
        let batch = vec![
            file("a.png", 1, None),
            file("b.txt", 1, None),
            file("c.png", 1, None),
            file("d.png", 1, None),
        ];
        let (ok, bad) = f.partition(batch);
        assert_eq!(
            ok.iter().map(|f| f.name()).collect::<Vec<_>>(),
            vec!["a.png", "c.png"]
        );
        assert_eq!(bad.len(), 2);
        assert_eq!(bad[0].1, FileRejection::Extension);
        assert_eq!(bad[1].1, FileRejection::TooMany);
    }

    #[test]
    fn picker_accept_uses_only_rules_the_dialog_can_represent() {
        let filter = FileFilter::new()
            .extensions(["png", ".JPG"])
            .content_types(["image/*", "application/pdf", "application/*+json", "*/*"]);
        assert_eq!(filter.picker_accept().as_deref(), Some(".png,.jpg"));

        assert_eq!(
            FileFilter::new()
                .content_types(["application/pdf", "application/*+json"])
                .picker_accept(),
            None
        );
        assert_eq!(
            FileFilter::new()
                .content_types(["image/*", "*/*"])
                .picker_accept(),
            None
        );

        assert_eq!(
            FileFilter::new()
                .extensions(["png"])
                .content_types(["image/*"])
                .picker_accept()
                .as_deref(),
            Some(".png")
        );
        assert_eq!(
            FileFilter::new()
                .content_types(["image/*", "application/pdf"])
                .picker_accept()
                .as_deref(),
            Some("image/*,application/pdf")
        );
        assert_eq!(
            FileFilter::new().max_size(10).picker_accept(),
            None,
            "non-picker rules must not create an empty accept restriction"
        );
        assert_eq!(
            FileFilter::new()
                .extensions([""])
                .content_types(["image/*"])
                .picker_accept(),
            None,
            "blank-only extension rule must not fall back to content_types"
        );
    }

    #[test]
    fn extension_filter_rejects_bare_dotfiles() {
        let f = FileFilter::new().extensions(["png"]);
        assert_eq!(
            f.check(&file(".png", 10, None)),
            Err(FileRejection::Extension),
            "bare dotfile .png has no stem and must not pass extension filter"
        );
        assert_eq!(
            f.check(&file(".PNG", 10, None)),
            Err(FileRejection::Extension)
        );
        assert!(f.check(&file("a.png", 10, None)).is_ok());
    }

    #[test]
    fn structured_suffix_rejects_malformed_empty_prefix_or_suffix() {
        let app_json = FileFilter::new().content_types(["application/*+json"]);
        assert_eq!(
            app_json.check(&file("bad", 1, Some("application/+json"))),
            Err(FileRejection::ContentType)
        );

        let trailing_plus = FileFilter::new().content_types(["application/*+"]);
        assert_eq!(
            trailing_plus.check(&file("bad", 1, Some("application/foo+"))),
            Err(FileRejection::ContentType)
        );
    }

    #[test]
    fn blank_only_filter_rules_fail_closed_instead_of_opening() {
        let blank_ext = FileFilter::new().extensions(["", "...", "  "]);
        assert_eq!(
            blank_ext.check(&file("photo.png", 10, Some("image/png"))),
            Err(FileRejection::Extension)
        );
        assert_eq!(blank_ext.picker_accept(), None);

        let blank_ct = FileFilter::new().content_types(["", "  ", "; charset=utf-8"]);
        assert_eq!(
            blank_ct.check(&file("photo.png", 10, Some("image/png"))),
            Err(FileRejection::ContentType)
        );
        assert_eq!(blank_ct.picker_accept(), None);

        let cleared = FileFilter::new().extensions(std::iter::empty::<&str>());
        assert!(cleared.check(&file("anything", 10, None)).is_ok());
    }

    #[test]
    fn hover_depth_never_emits_unbalanced_false_and_closes_on_disable() {
        let mut depth = HoverDepth::default();
        assert_eq!(depth.leave(false), None);
        assert_eq!(depth.drop_reset(), None);
        assert_eq!(depth.disable(true), None);

        assert_eq!(depth.enter(false), Some(true));
        assert_eq!(depth.enter(false), None);
        assert_eq!(depth.leave(false), None);
        assert_eq!(depth.disable(true), Some(false));
        assert!(!depth.is_over());
        assert_eq!(depth.leave(true), None);
        assert_eq!(depth.drop_reset(), None);
    }
}
