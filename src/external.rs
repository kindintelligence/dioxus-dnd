#![doc = include_str!("../docs/api/external-content.md")]

use std::fmt;

use dioxus::html::{FileData, HasFileData};
use dioxus::prelude::*;

#[cfg(feature = "serde")]
use crate::core::DndPayload;
use crate::core::{client_point, element_point, ElementTag, Point};
use crate::files::update_hover_depth;

/// External drag payload, decoded in order of specificity.
///
/// **Untrusted input:** sanitize [`ExternalPayload::Html`] before rendering
/// with `dangerous_inner_html`, and validate [`ExternalPayload::Url`] schemes
/// (e.g. reject `javascript:`, `data:`) before navigating or creating links.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExternalPayload {
    /// `text/uri-list` - links dragged from the URL bar, bookmarks, other tabs.
    /// May use any scheme; validate before use.
    Url(String),
    /// `text/html` - rich content (e.g. a selection dragged from a page).
    /// Arbitrary untrusted markup; sanitize before rendering.
    Html(String),
    /// `text/plain`.
    Text(String),
}

/// A decoded external drop.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct ExternalDrop {
    /// All representations the browser offered, most specific first.
    pub payloads: Vec<ExternalPayload>,
    /// Files, if the drag carried any (also see [`crate::files`]).
    pub files: Vec<FileData>,
    pub client: Point,
    pub element: Point,
}

impl fmt::Debug for ExternalDrop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file_names: Vec<String> = self.files.iter().map(FileData::name).collect();
        f.debug_struct("ExternalDrop")
            .field("payloads", &self.payloads)
            .field("files", &file_names)
            .field("client", &self.client)
            .field("element", &self.element)
            .finish()
    }
}

impl ExternalDrop {
    /// Construct an [`ExternalDrop`] from decoded payloads, files, and drop coordinates.
    #[must_use]
    pub const fn new(
        payloads: Vec<ExternalPayload>,
        files: Vec<FileData>,
        client: Point,
        element: Point,
    ) -> Self {
        Self {
            payloads,
            files,
            client,
            element,
        }
    }

    /// The most specific text-ish payload, if any.
    #[must_use]
    pub fn best(&self) -> Option<&ExternalPayload> {
        self.payloads.first()
    }

    /// First URL payload, parsed out of `text/uri-list` (one URL per line,
    /// `#` lines are comments).
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.payloads.iter().find_map(|p| match p {
            ExternalPayload::Url(u) => Some(u.as_str()),
            _ => None,
        })
    }

    /// First HTML payload (`text/html`). Arbitrary untrusted markup; sanitize
    /// before rendering.
    #[must_use]
    pub fn html(&self) -> Option<&str> {
        self.payloads.iter().find_map(|p| match p {
            ExternalPayload::Html(h) => Some(h.as_str()),
            _ => None,
        })
    }

    /// First plain-text payload.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.payloads.iter().find_map(|p| match p {
            ExternalPayload::Text(t) => Some(t.as_str()),
            _ => None,
        })
    }
}

/// Pure enter/leave/drop/disable hover-depth tracker ensuring `on_hover(false)`
/// only fires when a hover was actually active (`depth > 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HoverDepth(u32);

impl HoverDepth {
    #[must_use]
    pub(crate) const fn is_over(self) -> bool {
        self.0 > 0
    }

    pub(crate) fn enter(&mut self, disabled: bool) -> Option<bool> {
        if disabled {
            return None;
        }
        self.0 = self.0.saturating_add(1);
        (self.0 == 1).then_some(true)
    }

    pub(crate) fn leave(&mut self, disabled: bool) -> Option<bool> {
        if self.0 == 0 {
            return None;
        }
        if disabled {
            self.0 = 0;
            return Some(false);
        }
        self.0 -= 1;
        (self.0 == 0).then_some(false)
    }

    pub(crate) fn drop_reset(&mut self) -> Option<bool> {
        if self.0 > 0 {
            self.0 = 0;
            Some(false)
        } else {
            None
        }
    }

    pub(crate) fn disable(&mut self, disabled: bool) -> Option<bool> {
        if disabled && self.0 > 0 {
            self.0 = 0;
            Some(false)
        } else {
            None
        }
    }
}

/// Decode an incoming drag event's `DataTransfer` into [`ExternalPayload`]s.
#[must_use]
pub fn classify(evt: &DragEvent) -> Vec<ExternalPayload> {
    let dt = evt.data_transfer();
    let mut out = Vec::new();
    if let Some(uris) = dt.get_data("text/uri-list") {
        for line in uris.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                out.push(ExternalPayload::Url(line.to_string()));
            }
        }
    }
    if let Some(html) = dt.get_data("text/html") {
        if !html.is_empty() {
            out.push(ExternalPayload::Html(html));
        }
    }
    if let Some(text) = dt.get_data("text/plain") {
        if !text.is_empty() {
            out.push(ExternalPayload::Text(text));
        }
    }
    out
}

/// A zone accepting drops that originate outside the app.
///
/// While a drag hovers the zone the host carries `data-over="true"` (absent
/// otherwise) for styling without `on_hover` wiring.
#[component]
pub fn ExternalDropZone(
    on_drop: EventHandler<ExternalDrop>,
    /// Fired with `true`/`false` on hover enter/leave.
    #[props(default)]
    on_hover: Option<EventHandler<bool>>,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let depth = use_signal(HoverDepth::default);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "data-over",
            "ondragover",
            "ondragenter",
            "ondragleave",
            "ondrop",
        ],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 5);
    if depth().is_over() {
        merged_attrs.push(Attribute::new("data-over", "true", None, false));
    }
    merged_attrs.push(crate::core::components::event_attr(
        "ondragenter",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), |d| d.enter(false));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragleave",
        move |_: DragEvent| {
            update_hover_depth(depth, on_hover.as_ref(), |d| d.leave(false));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragover",
        move |evt: DragEvent| {
            evt.prevent_default();
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondrop",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), HoverDepth::drop_reset);
            let payloads = classify(&evt);
            let files = evt.files();
            if payloads.is_empty() && files.is_empty() {
                return;
            }
            on_drop.call(ExternalDrop::new(
                payloads,
                files,
                client_point(&evt),
                element_point(&evt),
            ));
        },
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    crate::core::components::render_element_tag!(as_tag, ..merged_attrs, { children })
}

/// Error produced when encoding, writing, or decoding a typed `DataTransfer` payload.
#[cfg(feature = "serde")]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TypedPayloadError {
    /// Failed to serialize the payload to JSON.
    Serialize(String),
    /// Failed to deserialize JSON into the expected type.
    Deserialize(String),
    /// The underlying browser `DataTransfer` rejected the operation.
    DataTransfer(String),
}

#[cfg(feature = "serde")]
impl fmt::Display for TypedPayloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Serialize(msg) => write!(f, "failed to serialize typed payload: {msg}"),
            Self::Deserialize(msg) => write!(f, "failed to deserialize typed payload: {msg}"),
            Self::DataTransfer(msg) => write!(f, "DataTransfer operation failed: {msg}"),
        }
    }
}

#[cfg(feature = "serde")]
impl std::error::Error for TypedPayloadError {}

/// JSON-encoded typed payloads over native `DataTransfer` under [`typed::MIME`],
/// wire-compatible with dioxus-html's `store`/`retrieve`.
///
/// For drags between windows of one app, prefer [`crate::core::DndWorld`].
/// Component wrappers: [`TypedDropZone`] and [`crate::dragout::TypedDragSource`].
#[cfg(feature = "serde")]
pub mod typed {
    use dioxus::html::DataTransfer;
    use dioxus::prelude::*;

    use super::TypedPayloadError;

    /// Wire MIME type for typed payloads, matching dioxus-html's
    /// `DataTransfer::store`/`retrieve` helpers.
    pub const MIME: &str = "application/json";

    /// Store a typed payload directly on a `DataTransfer`.
    pub fn store_in<T: serde::Serialize>(
        dt: &DataTransfer,
        value: &T,
    ) -> Result<(), TypedPayloadError> {
        let json = serde_json::to_string(value)
            .map_err(|e| TypedPayloadError::Serialize(e.to_string()))?;
        dt.set_data(MIME, &json)
            .map_err(TypedPayloadError::DataTransfer)
    }

    /// Retrieve a typed payload from a `DataTransfer`.
    ///
    /// Returns `Ok(None)` when absent or empty (DOM `getData` returns `""` for
    /// missing formats), and `Err` when JSON decoding fails.
    pub fn retrieve_from<T: for<'de> serde::Deserialize<'de>>(
        dt: &DataTransfer,
    ) -> Result<Option<T>, TypedPayloadError> {
        match dt.get_data(MIME) {
            Some(json) if !json.trim().is_empty() => serde_json::from_str(&json)
                .map(Some)
                .map_err(|e| TypedPayloadError::Deserialize(e.to_string())),
            _ => Ok(None),
        }
    }

    /// Store a typed payload on the drag's `DataTransfer`. Call in `ondragstart`.
    pub fn store<T: serde::Serialize>(evt: &DragEvent, value: &T) -> Result<(), TypedPayloadError> {
        store_in(&evt.data_transfer(), value)
    }

    /// Retrieve a typed payload from a drop's `DataTransfer`. Call in `ondrop`.
    pub fn retrieve<T: for<'de> serde::Deserialize<'de>>(
        evt: &DragEvent,
    ) -> Result<Option<T>, TypedPayloadError> {
        retrieve_from(&evt.data_transfer())
    }
}

/// A successfully decoded typed drop, as delivered by [`TypedDropZone`].
#[cfg(feature = "serde")]
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TypedDrop<T> {
    /// Decoded payload; treat as untrusted external input.
    pub payload: T,
    /// Pointer position in client (viewport) coordinates at drop time.
    pub client: Point,
    /// Pointer position relative to the zone's element.
    pub element: Point,
}

#[cfg(feature = "serde")]
impl<T> TypedDrop<T> {
    /// Construct a [`TypedDrop`] from a decoded payload and drop coordinates.
    #[must_use]
    pub const fn new(payload: T, client: Point, element: Point) -> Self {
        Self {
            payload,
            client,
            element,
        }
    }
}

/// Drop zone decoding [`typed::MIME`] JSON payloads into [`TypedDrop<T>`].
///
/// Sets `data-over="true"` on any hovering drag (`DataTransfer` is unreadable
/// during hover, so acceptance is checked on drop). Drops without a typed entry
/// are ignored; decode failures fire `on_invalid`.
#[cfg(feature = "serde")]
#[component]
pub fn TypedDropZone<T: serde::de::DeserializeOwned + DndPayload>(
    /// Fired with the decoded payload on a successful typed drop.
    on_drop: EventHandler<TypedDrop<T>>,
    /// Fired when a drop carried a [`typed::MIME`] entry that failed to
    /// decode as `T`.
    #[props(default)]
    on_invalid: Option<EventHandler<TypedPayloadError>>,
    /// Fired with `true`/`false` on hover enter/leave.
    #[props(default)]
    on_hover: Option<EventHandler<bool>>,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let depth = use_signal(HoverDepth::default);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "data-over",
            "ondragover",
            "ondragenter",
            "ondragleave",
            "ondrop",
        ],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 5);
    if depth().is_over() {
        merged_attrs.push(Attribute::new("data-over", "true", None, false));
    }
    merged_attrs.push(crate::core::components::event_attr(
        "ondragenter",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), |d| d.enter(false));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragleave",
        move |_: DragEvent| {
            update_hover_depth(depth, on_hover.as_ref(), |d| d.leave(false));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragover",
        move |evt: DragEvent| {
            evt.prevent_default();
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondrop",
        move |evt: DragEvent| {
            evt.prevent_default();
            update_hover_depth(depth, on_hover.as_ref(), HoverDepth::drop_reset);
            match typed::retrieve::<T>(&evt) {
                Ok(Some(payload)) => on_drop.call(TypedDrop::new(
                    payload,
                    client_point(&evt),
                    element_point(&evt),
                )),
                Ok(None) => {}
                Err(e) => {
                    if let Some(h) = &on_invalid {
                        h.call(e);
                    }
                }
            }
        },
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    crate::core::components::render_element_tag!(as_tag, ..merged_attrs, { children })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_drop_helpers_return_first_matching_payload() {
        let drop = ExternalDrop {
            payloads: vec![
                ExternalPayload::Url("https://example.com".into()),
                ExternalPayload::Html("<b>hello</b>".into()),
                ExternalPayload::Text("hello".into()),
            ],
            files: Vec::new(),
            client: Point::default(),
            element: Point::default(),
        };
        assert_eq!(drop.url(), Some("https://example.com"));
        assert_eq!(drop.html(), Some("<b>hello</b>"));
        assert_eq!(drop.text(), Some("hello"));
        assert_eq!(
            drop.best(),
            Some(&ExternalPayload::Url("https://example.com".into()))
        );

        let empty = ExternalDrop {
            payloads: Vec::new(),
            files: Vec::new(),
            client: Point::default(),
            element: Point::default(),
        };
        assert_eq!(empty.html(), None);
    }

    #[test]
    fn hover_depth_guards_against_unbalanced_false_events() {
        let mut depth = HoverDepth::default();
        assert_eq!(depth.leave(false), None);
        assert_eq!(depth.drop_reset(), None);

        assert_eq!(depth.enter(false), Some(true));
        assert!(depth.is_over());
        assert_eq!(depth.enter(false), None);
        assert_eq!(depth.leave(false), None);
        assert_eq!(depth.drop_reset(), Some(false));
        assert!(!depth.is_over());
        assert_eq!(depth.leave(false), None);
        assert_eq!(depth.drop_reset(), None);
    }
}
