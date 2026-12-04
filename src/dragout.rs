#![doc = include_str!("../docs/api/drag-out.md")]

use std::borrow::Cow;

use dioxus::prelude::*;

#[cfg(feature = "serde")]
use crate::core::DndPayload;
use crate::core::{DropEffect, ElementTag};
#[cfg(feature = "serde")]
use crate::external::TypedPayloadError;

/// A single `(format, data)` entry written onto an outbound `DataTransfer`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutboundEntry {
    pub format: String,
    pub data: String,
}

impl OutboundEntry {
    #[must_use]
    pub fn new(format: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            format: format.into(),
            data: data.into(),
        }
    }
}

/// What to place on the outbound `DataTransfer`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutboundContent {
    /// Plain text (`text/plain`).
    Text(String),
    /// A link: written as `text/uri-list` *and* `text/plain` (and, with a
    /// title, `text/html` as an anchor) so maximal targets understand it.
    Url {
        url: String,
        /// Optional human title, used for the HTML representation.
        title: Option<String>,
    },
    /// Rich content: `text/html` plus a plain-text fallback.
    Html {
        html: String,
        /// Written as `text/plain` for targets that don't take HTML.
        fallback_text: String,
    },
    /// Raw [`OutboundEntry`] items, written verbatim in order.
    Custom(Vec<OutboundEntry>),
}

impl From<String> for OutboundContent {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for OutboundContent {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl OutboundContent {
    /// Convenience constructor for [`OutboundContent::Url`].
    #[must_use]
    pub fn url(url: impl Into<String>, title: Option<&str>) -> Self {
        Self::Url {
            url: url.into(),
            title: title.map(str::to_string),
        }
    }

    /// The [`OutboundEntry`] list this content writes, in order.
    #[must_use]
    pub fn entries(&self) -> Vec<OutboundEntry> {
        match self {
            OutboundContent::Text(t) => vec![OutboundEntry::new("text/plain", t.clone())],
            OutboundContent::Url { url, title } => {
                let mut out = vec![
                    OutboundEntry::new("text/uri-list", sanitize_uri_list_entry(url)),
                    OutboundEntry::new("text/plain", url.clone()),
                ];
                if let Some(title) = title {
                    let anchor = if is_safe_href(url) {
                        format!(
                            r#"<a href="{}">{}</a>"#,
                            escape_html_attr(url),
                            escape_html_text(title)
                        )
                    } else {
                        format!("<a>{}</a>", escape_html_text(title))
                    };
                    out.push(OutboundEntry::new("text/html", anchor));
                }
                out
            }
            OutboundContent::Html {
                html,
                fallback_text,
            } => vec![
                OutboundEntry::new("text/html", html.clone()),
                OutboundEntry::new("text/plain", fallback_text.clone()),
            ],
            OutboundContent::Custom(entries) => entries.clone(),
        }
    }
}

#[must_use]
fn escape_html_attr(s: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut last = 0;
    for (ix, ch) in s.char_indices() {
        let escaped = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            _ => continue,
        };
        let buf = out.get_or_insert_with(|| String::with_capacity(s.len() + 8));
        buf.push_str(&s[last..ix]);
        buf.push_str(escaped);
        last = ix + ch.len_utf8();
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&s[last..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(s),
    }
}

#[must_use]
fn escape_html_text(s: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut last = 0;
    for (ix, ch) in s.char_indices() {
        let escaped = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            _ => continue,
        };
        let buf = out.get_or_insert_with(|| String::with_capacity(s.len() + 8));
        buf.push_str(&s[last..ix]);
        buf.push_str(escaped);
        last = ix + ch.len_utf8();
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&s[last..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(s),
    }
}

/// Strip CR/LF so an untrusted URL cannot inject extra `text/uri-list` lines (RFC 2483).
#[must_use]
fn sanitize_uri_list_entry(url: &str) -> String {
    url.chars().filter(|&c| c != '\r' && c != '\n').collect()
}

/// Mirrors WHATWG URL preprocessing by stripping control characters before
/// scheme inspection, preventing bypassed schemes like `java\tscript:`.
#[must_use]
fn is_safe_href(url: &str) -> bool {
    let sanitized: String = url.chars().filter(|c| !c.is_control()).collect();
    let trimmed = sanitized.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    match trimmed.find([':', '/', '?', '#']) {
        Some(ix) if trimmed.as_bytes()[ix] == b':' => {
            let scheme = trimmed[..ix].to_ascii_lowercase();
            matches!(scheme.as_str(), "http" | "https" | "mailto" | "tel")
        }
        // Relative URL (no scheme before `/`, `?`, `#`, or end of string).
        _ => true,
    }
}

/// Makes its children draggable *out of the app*, populating the native
/// `DataTransfer` on drag start.
#[component]
pub fn ExternalDragSource(
    /// The content written to the drag's `DataTransfer`.
    #[props(into)]
    content: OutboundContent,
    /// Effect advertised to the receiving application. Defaults to `Copy`.
    #[props(default = DropEffect::Copy)]
    effect: DropEffect,
    /// Disable without unmounting.
    #[props(default)]
    disabled: bool,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &["draggable", "ondragstart", "data-disabled", "aria-disabled"],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 4);
    if disabled {
        merged_attrs.push(Attribute::new("aria-disabled", "true", None, false));
        merged_attrs.push(Attribute::new("data-disabled", "true", None, false));
    }
    merged_attrs.push(Attribute::new(
        "draggable",
        if disabled { "false" } else { "true" },
        None,
        false,
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragstart",
        move |evt: DragEvent| {
            if disabled {
                evt.prevent_default();
                return;
            }
            evt.stop_propagation();
            let dt = evt.data_transfer();
            for entry in content.entries() {
                let _ = dt.set_data(&entry.format, &entry.data);
            }
            dt.set_effect_allowed(effect.as_str());
        },
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    crate::core::components::render_element_tag!(as_tag, ..merged_attrs, { children })
}

/// Makes children draggable with a JSON-serialized payload under
/// [`crate::external::typed::MIME`] plus a `text/plain` fallback for
/// [`crate::external::TypedDropZone`] or external apps.
///
/// For same-app multi-window drags, prefer [`crate::core::DndWorld`].
/// Serialization and `DataTransfer` write errors notify `on_error`.
#[cfg(feature = "serde")]
#[component]
pub fn TypedDragSource<T: serde::Serialize + DndPayload>(
    /// The value serialized onto the drag's `DataTransfer`.
    payload: T,
    /// The `text/plain` fallback written alongside the JSON. Defaults to
    /// the JSON itself, which pastes legibly into text targets.
    #[props(default)]
    fallback_text: Option<String>,
    /// Effect advertised to the receiving application. Defaults to `Copy`.
    #[props(default = DropEffect::Copy)]
    effect: DropEffect,
    /// Disable without unmounting.
    #[props(default)]
    disabled: bool,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Fired when serialization or `DataTransfer` writes fail at drag start.
    #[props(default)]
    on_error: Option<EventHandler<TypedPayloadError>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &["draggable", "ondragstart", "data-disabled", "aria-disabled"],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 4);
    if disabled {
        merged_attrs.push(Attribute::new("aria-disabled", "true", None, false));
        merged_attrs.push(Attribute::new("data-disabled", "true", None, false));
    }
    merged_attrs.push(Attribute::new(
        "draggable",
        if disabled { "false" } else { "true" },
        None,
        false,
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragstart",
        move |evt: DragEvent| {
            if disabled {
                evt.prevent_default();
                return;
            }
            evt.stop_propagation();
            let dt = evt.data_transfer();
            let json = match serde_json::to_string(&payload) {
                Ok(json) => {
                    if let Err(err) = dt.set_data(crate::external::typed::MIME, &json) {
                        if let Some(h) = &on_error {
                            h.call(TypedPayloadError::DataTransfer(err));
                        }
                    }
                    Some(json)
                }
                Err(e) => {
                    if let Some(h) = &on_error {
                        h.call(TypedPayloadError::Serialize(e.to_string()));
                    }
                    None
                }
            };
            if let Some(text) = fallback_text.clone().or(json) {
                if let Err(err) = dt.set_data("text/plain", &text) {
                    if let Some(h) = &on_error {
                        h.call(TypedPayloadError::DataTransfer(err));
                    }
                }
            }
            dt.set_effect_allowed(effect.as_str());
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
    use crate::test::harness::TestDom;

    #[test]
    fn url_content_covers_all_formats() {
        let c = OutboundContent::url("https://example.com", Some("Example"));
        let e = c.entries();
        assert_eq!(e[0].format, "text/uri-list");
        assert_eq!(
            e[1],
            OutboundEntry::new("text/plain", "https://example.com")
        );
        assert!(e[2].data.contains(r#"href="https://example.com""#));

        assert_eq!(OutboundContent::url("https://x.y", None).entries().len(), 2);
    }

    #[test]
    fn url_html_entry_escapes_attribute_and_text() {
        let c = OutboundContent::url("https://x.y/?a=1&b=\"2\"", Some("A & B <img src=x>"));
        let html = &c.entries()[2].data;
        assert_eq!(
            html,
            r#"<a href="https://x.y/?a=1&amp;b=&quot;2&quot;">A &amp; B &lt;img src=x&gt;</a>"#
        );
        assert_eq!(c.entries()[1].data, "https://x.y/?a=1&b=\"2\"");

        assert!(matches!(
            escape_html_attr("https://example.com/path"),
            Cow::Borrowed("https://example.com/path")
        ));
        assert_eq!(
            escape_html_attr(r#"&<>"'"#),
            Cow::Owned::<str>("&amp;&lt;&gt;&quot;&#39;".to_string())
        );
        assert!(matches!(escape_html_text("plain"), Cow::Borrowed("plain")));
    }

    #[test]
    fn url_html_entry_drops_href_for_dangerous_schemes_including_control_chars() {
        for bad in [
            "javascript:alert(1)",
            "  JavaScript:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:alert(1)",
            "java\rscript:alert(1)",
            "\x00javascript:alert(1)",
            "ja\x0bvascript:alert(1)",
            "data:text/html,<script>",
            "data\r:text/html,<script>alert(1)</script>",
            "da\tta:text/html,hi",
            "vbscript:msgbox",
            "vb\nscript:msgbox(1)",
            "file:///etc/passwd",
            "",
            "   \t\r\n",
        ] {
            let c = OutboundContent::url(bad, Some("click"));
            let html = &c.entries()[2].data;
            assert!(!html.contains("href="), "{bad:?} kept an href: {html}");
            assert_eq!(html, "<a>click</a>");
        }
        for good in [
            "https://example.com/a?b=1",
            "http://example.com",
            "mailto:a@b.c",
            "tel:+15551234",
            "/docs/guide",
            "./page:1",
            "#section:2",
            "?q=a:b",
            "relative/path.html",
        ] {
            let c = OutboundContent::url(good, Some("link"));
            let html = &c.entries()[2].data;
            assert!(html.contains("href="), "{good:?} lost its href: {html}");
        }
    }

    #[test]
    fn uri_list_strips_cr_and_lf_to_prevent_multi_uri_injection() {
        let c = OutboundContent::url(
            "https://good.example\r\nhttps://evil.example\n#comment",
            Some("Good"),
        );
        let entries = c.entries();
        assert_eq!(entries[0].format, "text/uri-list");
        assert!(!entries[0].data.contains('\r'));
        assert!(!entries[0].data.contains('\n'));
        assert_eq!(
            entries[0].data,
            "https://good.examplehttps://evil.example#comment"
        );
    }

    #[test]
    fn external_drag_source_emits_disabled_state_attributes() {
        fn app() -> Element {
            rsx! {
                ExternalDragSource {
                    content: OutboundContent::from("hi"),
                    "enabled"
                }
                ExternalDragSource {
                    content: OutboundContent::from(String::from("no")),
                    disabled: true,
                    "disabled"
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains(r#"data-disabled="true""#),
            "missing data-disabled: {html}"
        );
        assert!(
            html.contains(r#"aria-disabled="true""#),
            "missing aria-disabled: {html}"
        );
        assert_eq!(
            html.matches(r#"data-disabled="true""#).count(),
            1,
            "enabled source must not carry data-disabled: {html}"
        );
    }
}
