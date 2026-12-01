//! Shared component-library chrome for the dioxus-dnd gallery:
//! crisp neutral light/dark tokens, iconic DnD mark, Preview/Code workbench,
//! syntax highlighting, icons, and compact API reference tables.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

/// Draggable item surface: crisp card with 1px hairline border that melts into a lifted fill on hover.
pub const ITEM: &str = "group block cursor-grab select-none rounded-lg border border-zinc-200/90 bg-white px-3 py-2 text-[13px] text-zinc-900 shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition hover:border-transparent hover:bg-zinc-100/90 hover:shadow-none active:cursor-grabbing data-dragging:opacity-40 dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_1px_2px_rgba(0,0,0,0.4)] dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:shadow-none";

/// Flex layout wrapper placed inside `Draggable`.
pub const ROW: &str = "flex w-full items-center gap-2.5";

/// Lifted drag overlay card for `DragOverlay { match_source: true }`.
pub const GHOST: &str = "pointer-events-none flex items-center gap-2.5 rounded-lg border border-zinc-200 bg-white px-3 py-2 text-[13px] text-zinc-900 shadow-[0_12px_30px_-8px_rgba(9,9,11,0.16),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_14px_34px_-8px_rgba(0,0,0,0.65)]";

/// Drop zone container with crisp active/over feedback in light and dark modes.
pub const ZONE: &str = "rounded-lg border border-dashed border-zinc-300 bg-white/80 p-3 min-h-24 transition space-y-2 data-active:border-blue-400 data-active:bg-blue-50/40 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50/80 dark:border-zinc-700 dark:bg-zinc-900/60 dark:data-active:border-blue-500/70 dark:data-active:bg-blue-950/30 dark:data-over:border-solid dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60";

/// Recessed panel container for lists, columns, and trays.
pub const PANEL: &str = "rounded-lg border border-zinc-200/75 bg-white/85 shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/65 dark:bg-zinc-900/70 dark:shadow-none";

/// Shared `SortableList` rail container and `[data-dnd-motion]` divider, hover, and dragging classes.
pub const SORTABLE_RAIL: &str = "relative overflow-hidden rounded-lg border border-zinc-200/80 bg-white/95 shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/80 dark:bg-zinc-900/90 dark:shadow-none [&>[data-dnd-motion]]:bg-white [&>[data-dnd-motion]]:transition-colors dark:[&>[data-dnd-motion]]:bg-zinc-900 [&>[data-dnd-motion]+[data-dnd-motion]]:border-t [&>[data-dnd-motion]+[data-dnd-motion]]:border-zinc-100/90 dark:[&>[data-dnd-motion]+[data-dnd-motion]]:border-zinc-800/70 [&>[data-dnd-motion]:hover]:bg-zinc-50 dark:[&>[data-dnd-motion]:hover]:bg-zinc-800/50 [&>[data-dnd-motion][data-dragging]]:relative [&>[data-dnd-motion][data-dragging]]:z-10 [&>[data-dnd-motion][data-dragging]]:bg-zinc-100 [&>[data-dnd-motion][data-dragging]]:shadow-[0_6px_18px_-6px_rgba(9,9,11,0.16)] dark:[&>[data-dnd-motion][data-dragging]]:bg-zinc-800 dark:[&>[data-dnd-motion][data-dragging]]:shadow-[0_8px_22px_-6px_rgba(0,0,0,0.65)]";

/// Flush squircle track for segmented tab controls.
pub const SEG_TRACK: &str = "inline-flex items-center rounded-md bg-zinc-100 dark:bg-zinc-800/60";

/// Full-width flush squircle track for inspector and sidecar tab bars.
pub const SEG_TRACK_FILL: &str =
    "flex w-full items-center rounded-md bg-zinc-100 dark:bg-zinc-800/60";

/// Flush squircle tab button class matching `SEG_TRACK`.
pub fn seg_tab(active: bool) -> &'static str {
    if active {
        "rounded-md bg-white px-2.5 py-1 text-[11.5px] font-medium text-zinc-950 shadow-[0_1px_2px_rgba(9,9,11,0.04)] ring-1 ring-inset ring-zinc-200/80 transition dark:bg-zinc-700/70 dark:text-zinc-50 dark:shadow-none dark:ring-zinc-600/40"
    } else {
        "rounded-md px-2.5 py-1 text-[11.5px] font-medium text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-50"
    }
}

/// Full-width equal-flex tab button matching `SEG_TRACK_FILL`.
pub fn seg_tab_fill(active: bool) -> &'static str {
    if active {
        "flex-1 rounded-md bg-white px-2.5 py-1 text-center text-[11.5px] font-medium text-zinc-950 shadow-[0_1px_2px_rgba(9,9,11,0.04)] ring-1 ring-inset ring-zinc-200/80 transition dark:bg-zinc-700/70 dark:text-zinc-50 dark:shadow-none dark:ring-zinc-600/40"
    } else {
        "flex-1 rounded-md px-2.5 py-1 text-center text-[11.5px] font-medium text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-50"
    }
}

/// Compact segmented tab button matching `SEG_TRACK`.
pub fn seg_tab_sm(active: bool) -> &'static str {
    if active {
        "rounded-md bg-white px-2.5 py-0.5 text-[10.5px] font-medium text-zinc-950 shadow-[0_1px_2px_rgba(9,9,11,0.04)] ring-1 ring-inset ring-zinc-200/80 transition dark:bg-zinc-700/70 dark:text-zinc-50 dark:shadow-none dark:ring-zinc-600/40"
    } else {
        "rounded-md px-2.5 py-0.5 text-[10.5px] font-medium text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-50"
    }
}

/// Standard drop-settle transition shared across gallery demos.
pub fn gallery_settle() -> SettleConfig {
    SettleConfig::new(Duration::from_millis(200)).with_easing("cubic-bezier(0.22, 1, 0.36, 1)")
}

/// Subtle dot-grid canvas backdrop styled via CSS variables so light/dark switch seamlessly.
pub const DOT_GRID: &str = "dnd-dot-grid";

pub const BASE_CSS: &str = r#"
:root {
  --dnd-bg: #FFFFFF;
  --dnd-dot-bg: #FAFAFA;
  --dnd-dot-color: #E4E4E7;
  --dnd-scroll-thumb: #D4D4D8;
  --dnd-scroll-thumb-hover: #A1A1AA;
  --dnd-tree-line: #18181B;
  --dnd-code-bg: #FAFAFA;
  --dnd-code-fg: #18181B;
  --code-ty: #0369A1;
  --code-prop: #6D28D9;
  --code-kw: #BE185D;
  --code-str: #15803D;
  --code-num: #C2410C;
  --code-com: #71717A;
  --code-pun: #52525B;
  color-scheme: light;
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) {
    --dnd-bg: #09090B;
    --dnd-dot-bg: #0E0E11;
    --dnd-dot-color: #27272A;
    --dnd-scroll-thumb: #27272A;
    --dnd-scroll-thumb-hover: #3F3F46;
    --dnd-tree-line: #E4E4E7;
    --dnd-code-bg: #09090B;
    --dnd-code-fg: #E4E4E7;
    --code-ty: #7DD3FC;
    --code-prop: #C4B5FD;
    --code-kw: #F472B6;
    --code-str: #86EFAC;
    --code-num: #FDBA74;
    --code-com: #71717A;
    --code-pun: #A1A1AA;
    color-scheme: dark;
  }
}
html.dark {
  --dnd-bg: #09090B;
  --dnd-dot-bg: #0E0E11;
  --dnd-dot-color: #27272A;
  --dnd-scroll-thumb: #27272A;
  --dnd-scroll-thumb-hover: #3F3F46;
  --dnd-tree-line: #E4E4E7;
  --dnd-code-bg: #09090B;
  --dnd-code-fg: #E4E4E7;
  --code-ty: #7DD3FC;
  --code-prop: #C4B5FD;
  --code-kw: #F472B6;
  --code-str: #86EFAC;
  --code-num: #FDBA74;
  --code-com: #71717A;
  --code-pun: #A1A1AA;
  color-scheme: dark;
}
html.dnd-no-theme-transition,
html.dnd-no-theme-transition *,
html.dnd-no-theme-transition *::before,
html.dnd-no-theme-transition *::after {
  transition: none !important;
}
::-webkit-scrollbar {
  width: 5px;
  height: 5px;
}
::-webkit-scrollbar-track {
  background: transparent;
}
::-webkit-scrollbar-thumb {
  background: var(--dnd-scroll-thumb);
  border-radius: 9999px;
}
::-webkit-scrollbar-thumb:hover {
  background: var(--dnd-scroll-thumb-hover);
}
@supports not selector(::-webkit-scrollbar) {
  * {
    scrollbar-width: thin;
    scrollbar-color: var(--dnd-scroll-thumb) transparent;
  }
}
.dnd-tree-row {
  position: relative;
}
.dnd-tree-row[data-intent="before"]::before,
.dnd-tree-row[data-intent="after"]::after {
  content: "";
  position: absolute;
  left: var(--tree-line-x, 12px);
  right: 8px;
  height: 1.5px;
  background: var(--dnd-tree-line);
  pointer-events: none;
  z-index: 20;
}
.dnd-tree-row[data-intent="before"]::before {
  top: -0.75px;
}
.dnd-tree-row[data-intent="after"]::after {
  bottom: -0.75px;
}
.dnd-tree-row[data-intent="after"][data-target-depth="0"]::after { left: 20px; }
.dnd-tree-row[data-intent="after"][data-target-depth="1"]::after { left: 36px; }
.dnd-tree-row[data-intent="after"][data-target-depth="2"]::after { left: 52px; }
.dnd-tree-row[data-intent="after"][data-target-depth="3"]::after { left: 68px; }
.dnd-tree-row[data-intent="after"][data-target-depth="4"]::after { left: 84px; }
.dnd-tree-row[data-intent="after"][data-target-depth="5"]::after { left: 100px; }
.dnd-tree-row[data-rejected] {
  background: rgba(244, 63, 94, 0.1);
  box-shadow: inset 0 0 0 1px rgba(244, 63, 94, 0.4);
}
.dnd-sortable-item[data-edge] {
  position: relative;
}
.dnd-sortable-item[data-edge="top"]:not([data-dragging="true"])::before,
.dnd-sortable-item[data-edge="bottom"]:not([data-dragging="true"])::after {
  content: "";
  position: absolute;
  left: 4px;
  right: 4px;
  height: 2px;
  background: var(--dnd-tree-line);
  border-radius: 1px;
  pointer-events: none;
  z-index: 20;
}
.dnd-sortable-item[data-edge="top"]:not([data-dragging="true"])::before {
  top: -5px;
}
.dnd-sortable-item[data-edge="bottom"]:not([data-dragging="true"])::after {
  bottom: -5px;
}
html {
  font-family: 'Inter', ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif;
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
  text-rendering: optimizeLegibility;
  -webkit-tap-highlight-color: transparent;
  background: var(--dnd-bg);
}
.dnd-dot-grid {
  background-color: var(--dnd-dot-bg);
  background-image: radial-gradient(var(--dnd-dot-color) 1px, transparent 1px);
  background-size: 16px 16px;
}
.dnd-workflow-grid {
  background-color: #FAFAFA;
  background-image: radial-gradient(#E4E4E7 1px, transparent 1px);
  background-size: 16px 16px;
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-workflow-grid {
    background-color: #09090B;
    background-image: radial-gradient(#232329 1px, transparent 1px);
  }
}
html.dark .dnd-workflow-grid {
  background-color: #09090B;
  background-image: radial-gradient(#232329 1px, transparent 1px);
}
@keyframes dnd-edge-flow {
  to { stroke-dashoffset: -16; }
}
.dnd-edge-flow {
  animation: dnd-edge-flow 0.75s linear infinite;
}
pre, code, kbd {
  font-family: 'Geist Mono', ui-monospace, 'SF Mono', Menlo, monospace;
}
*:focus:not(:focus-visible) { outline: none; }
[aria-roledescription="draggable"]:focus-visible {
  outline: 2px solid #2563EB;
  outline-offset: 2px;
  border-radius: 8px;
}
.dnd-code-surface {
  background: var(--dnd-code-bg);
  color: var(--dnd-code-fg);
}
.code-ty   { color: var(--code-ty); font-weight: 500; }
.code-prop { color: var(--code-prop); }
.code-kw   { color: var(--code-kw); font-weight: 500; }
.code-str  { color: var(--code-str); }
.code-num  { color: var(--code-num); }
.code-com  { color: var(--code-com); font-style: italic; }
.code-pun  { color: var(--code-pun); }
"#;

/// User-selectable color theme.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    System,
    Dark,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Light => "light",
            ThemeMode::System => "system",
            ThemeMode::Dark => "dark",
        }
    }
}

/// Applies `.dark`/`.light` on `<html>` with CSS transitions suppressed for one
/// paint frame so every component, border, icon, and code block repaints together.
pub fn apply_theme_now(mode: ThemeMode) {
    let mode_str = mode.as_str();
    let js = format!(
        r#"(function() {{
            var mode = '{mode_str}';
            try {{ localStorage.setItem('dnd-theme', mode); }} catch (_) {{}}
            var mq = window.matchMedia('(prefers-color-scheme: dark)');
            function apply() {{
                var root = document.documentElement;
                var isDark = mode === 'dark' || (mode === 'system' && mq.matches);
                if (root.classList.contains('dark') === isDark && root.classList.contains('light') === !isDark) {{
                    return;
                }}
                if (window.__dndThemeRaf1) {{ cancelAnimationFrame(window.__dndThemeRaf1); window.__dndThemeRaf1 = 0; }}
                if (window.__dndThemeRaf2) {{ cancelAnimationFrame(window.__dndThemeRaf2); window.__dndThemeRaf2 = 0; }}
                root.classList.add('dnd-no-theme-transition');
                root.classList.toggle('dark', isDark);
                root.classList.toggle('light', !isDark);
                void root.offsetHeight;
                window.__dndThemeRaf1 = requestAnimationFrame(function() {{
                    window.__dndThemeRaf1 = 0;
                    window.__dndThemeRaf2 = requestAnimationFrame(function() {{
                        window.__dndThemeRaf2 = 0;
                        root.classList.remove('dnd-no-theme-transition');
                    }});
                }});
            }}
            apply();
            if (window.__dndThemeListener) {{
                mq.removeEventListener('change', window.__dndThemeListener);
                window.__dndThemeListener = null;
            }}
            if (mode === 'system') {{
                window.__dndThemeListener = apply;
                mq.addEventListener('change', apply);
            }}
        }})();"#,
    );
    let _ = document::eval(&js);
}

/// Clean geometric DnD brand mark: a precision lifted square card rising off
/// a dashed drop-target slot, with a subtle cobalt corner anchor.
#[component]
pub fn DndLogo() -> Element {
    rsx! {
        svg {
            class: "h-7 w-7 shrink-0",
            "viewBox": "0 0 28 28",
            fill: "none",
            "aria-hidden": "true",
            rect {
                x: "2.75",
                y: "9.75",
                width: "14.5",
                height: "14.5",
                rx: "3.25",
                stroke: "currentColor",
                "stroke-opacity": "0.35",
                "stroke-width": "1.5",
                "stroke-dasharray": "3 2.5",
            }
            rect {
                x: "9.5",
                y: "3.5",
                width: "15.5",
                height: "15.5",
                rx: "3.5",
                class: "fill-zinc-950 dark:fill-zinc-100",
            }
            rect { x: "14", y: "8", width: "2.4", height: "2.4", rx: "0.5", class: "fill-white dark:fill-zinc-950" }
            rect { x: "18.1", y: "8", width: "2.4", height: "2.4", rx: "0.5", class: "fill-blue-400 dark:fill-blue-600" }
            rect { x: "14", y: "12.1", width: "2.4", height: "2.4", rx: "0.5", class: "fill-white/70 dark:fill-zinc-950/70" }
            rect { x: "18.1", y: "12.1", width: "2.4", height: "2.4", rx: "0.5", class: "fill-white dark:fill-zinc-950" }
        }
    }
}

/// Icon-only Light / System / Dark theme switcher.
#[component]
pub fn ThemeToggle(mut mode: Signal<ThemeMode>) -> Element {
    let btn = |active: bool| {
        if active {
            "grid h-7 w-8 place-items-center rounded-md bg-white text-zinc-950 shadow-[0_1px_2px_rgba(9,9,11,0.04)] ring-1 ring-inset ring-zinc-200/80 transition dark:bg-zinc-700/70 dark:text-zinc-50 dark:shadow-none dark:ring-zinc-600/40"
        } else {
            "grid h-7 w-8 place-items-center rounded-md text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-50"
        }
    };

    let mut select = move |next: ThemeMode| {
        apply_theme_now(next);
        mode.set(next);
    };

    rsx! {
        div {
            role: "radiogroup",
            aria_label: "Color theme",
            class: SEG_TRACK,
            button {
                r#type: "button",
                role: "radio",
                aria_checked: if mode() == ThemeMode::Light { "true" } else { "false" },
                aria_label: "Light theme",
                title: "Light",
                class: btn(mode() == ThemeMode::Light),
                onclick: move |_| select(ThemeMode::Light),
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 16 16",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "aria-hidden": "true",
                    circle { cx: "8", cy: "8", r: "2.75" }
                    path { d: "M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.58 3.58l1.06 1.06M11.36 11.36l1.06 1.06M12.42 3.58l-1.06 1.06M4.64 11.36l-1.06 1.06" }
                }
            }
            button {
                r#type: "button",
                role: "radio",
                aria_checked: if mode() == ThemeMode::System { "true" } else { "false" },
                aria_label: "System theme",
                title: "System",
                class: btn(mode() == ThemeMode::System),
                onclick: move |_| select(ThemeMode::System),
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 16 16",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    rect { x: "2", y: "2.5", width: "12", height: "8.5", rx: "1.5" }
                    path { d: "M5.5 13.5h5M8 11v2.5" }
                }
            }
            button {
                r#type: "button",
                role: "radio",
                aria_checked: if mode() == ThemeMode::Dark { "true" } else { "false" },
                aria_label: "Dark theme",
                title: "Dark",
                class: btn(mode() == ThemeMode::Dark),
                onclick: move |_| select(ThemeMode::Dark),
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 16 16",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    path { d: "M13.25 9.6A5.25 5.25 0 0 1 6.4 2.75a5.5 5.5 0 1 0 6.85 6.85Z" }
                }
            }
        }
    }
}

/// Compact 6-square drag grip icon.
#[component]
pub fn GripIcon() -> Element {
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0 text-zinc-300 transition-colors group-hover:text-zinc-500 dark:text-zinc-600 dark:group-hover:text-zinc-400",
            "viewBox": "0 0 12 16",
            fill: "currentColor",
            "aria-hidden": "true",
            rect { x: "2.4", y: "2.4", width: "2.2", height: "2.2", rx: "0.4" }
            rect { x: "7.4", y: "2.4", width: "2.2", height: "2.2", rx: "0.4" }
            rect { x: "2.4", y: "6.9", width: "2.2", height: "2.2", rx: "0.4" }
            rect { x: "7.4", y: "6.9", width: "2.2", height: "2.2", rx: "0.4" }
            rect { x: "2.4", y: "11.4", width: "2.2", height: "2.2", rx: "0.4" }
            rect { x: "7.4", y: "11.4", width: "2.2", height: "2.2", rx: "0.4" }
        }
    }
}

/// Mobile menu / close toggle icon.
#[component]
pub fn MenuIcon(open: bool) -> Element {
    rsx! {
        svg {
            class: "h-4 w-4",
            "viewBox": "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.6",
            "stroke-linecap": "round",
            "aria-hidden": "true",
            if open {
                path { d: "M4 4l8 8M12 4l-8 8" }
            } else {
                path { d: "M2.5 4.5h11M2.5 8h11M2.5 11.5h11" }
            }
        }
    }
}

/// Small document glyph for file rows and upload chips.
#[component]
pub fn DocGlyph() -> Element {
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0",
            "viewBox": "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.75",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            path { d: "M6 3.5h7l5 5V20a1.5 1.5 0 0 1-1.5 1.5H6A1.5 1.5 0 0 1 4.5 20V5A1.5 1.5 0 0 1 6 3.5Z" }
            path { d: "M13 3.5V9h5" }
        }
    }
}

// --- shared card model -------------------------------------------------------

#[derive(Clone, PartialEq)]
pub struct Card {
    pub id: u32,
    pub title: String,
    pub sub: String,
}

impl Card {
    pub fn new(id: u32, title: &str, sub: &str) -> Self {
        Card {
            id,
            title: title.into(),
            sub: sub.into(),
        }
    }
}

/// Stable accent swatch derived from item id.
pub fn swatch(id: u32) -> &'static str {
    const C: [&str; 4] = [
        "bg-blue-500",
        "bg-emerald-500",
        "bg-amber-500",
        "bg-violet-500",
    ];
    C[id as usize % C.len()]
}

/// Compact card face with drag grip, square color bar, title, and optional subtitle.
#[component]
pub fn CardFace(card: Card) -> Element {
    rsx! {
        GripIcon {}
        span { class: "h-6 w-1 shrink-0 rounded-[2px] {swatch(card.id)}" }
        div { class: "min-w-0 flex-1",
            div { class: "truncate font-medium text-zinc-900 dark:text-zinc-100", "{card.title}" }
            if !card.sub.is_empty() {
                div { class: "truncate text-[11.5px] text-zinc-500 dark:text-zinc-400", "{card.sub}" }
            }
        }
    }
}

/// Shared `DragOverlay` body rendering the active `Card` payload with `CardFace`.
#[component]
pub fn CardGhost() -> Element {
    let dnd = use_dnd::<Card>();
    rsx! {
        if let Some(card) = dnd.payload() {
            CardFace { card }
        }
    }
}

// --- component page scaffold -------------------------------------------------

/// Concise component header: title, API primitive pill, one-line summary.
#[component]
pub fn ComponentHeader(title: String, primitive: String, summary: String) -> Element {
    rsx! {
        header { class: "mb-6",
            div { class: "flex flex-wrap items-center gap-2.5",
                h1 { class: "text-2xl font-semibold tracking-tight text-zinc-950 dark:text-zinc-50",
                    "{title}"
                }
                code { class: "rounded-md border border-zinc-200 bg-zinc-100/80 px-2 py-0.5 text-[11.5px] font-medium text-zinc-700 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300",
                    "{primitive}"
                }
            }
            p { class: "mt-1.5 text-[14px] text-zinc-500 dark:text-zinc-400", "{summary}" }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DemoTab {
    Preview,
    Code,
}

/// Tabbed Preview / Code workbench: the interactive demo lives in `Preview`
/// on a subtle dot-grid stage; `Code` renders the clean RSX snippet in place.
#[component]
pub fn DemoFrame(
    code: String,
    hint: String,
    #[props(default)] flush: bool,
    children: Element,
) -> Element {
    let mut tab = use_signal(|| DemoTab::Preview);
    let current = tab();

    rsx! {
        section { class: "overflow-hidden rounded-xl border border-zinc-200/75 bg-white/85 shadow-[0_1px_3px_rgba(9,9,11,0.03)] dark:border-zinc-800/65 dark:bg-zinc-950/65 dark:shadow-none",
            div { class: "flex flex-wrap items-center justify-between gap-3 border-b border-zinc-200/70 bg-zinc-50/55 px-3.5 py-2 dark:border-zinc-800/60 dark:bg-zinc-900/45",
                div { role: "tablist", aria_label: "Demo view", class: SEG_TRACK,
                    button {
                        r#type: "button",
                        role: "tab",
                        aria_selected: if current == DemoTab::Preview { "true" } else { "false" },
                        class: seg_tab(current == DemoTab::Preview),
                        onclick: move |_| tab.set(DemoTab::Preview),
                        "Preview"
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        aria_selected: if current == DemoTab::Code { "true" } else { "false" },
                        class: seg_tab(current == DemoTab::Code),
                        onclick: move |_| tab.set(DemoTab::Code),
                        "Code"
                    }
                }
                p { class: "text-[12px] text-zinc-500/90 dark:text-zinc-400/85", "{hint}" }
            }
            if current == DemoTab::Preview {
                if flush {
                    div {
                        {children}
                    }
                } else {
                    div { class: "{DOT_GRID} p-5 sm:p-6",
                        {children}
                    }
                }
            } else {
                div { class: "dnd-code-surface",
                    CodeBlock { code }
                }
            }
        }
    }
}

/// Compact API reference section under the workbench.
#[component]
pub fn ApiSection(children: Element) -> Element {
    rsx! {
        section { class: "mt-8 space-y-4",
            h2 { class: "text-[13px] font-semibold tracking-tight text-zinc-950/90 dark:text-zinc-100/90",
                "API Reference"
            }
            {children}
        }
    }
}

/// Clean 3-column API table (`Name`, `Type`, `Description`).
#[component]
pub fn PropsTable(title: String, rows: Vec<(&'static str, &'static str, &'static str)>) -> Element {
    rsx! {
        div { class: "overflow-hidden rounded-lg border border-zinc-200/75 bg-white/75 backdrop-blur-[2px] dark:border-zinc-800/60 dark:bg-zinc-950/50",
            div { class: "border-b border-zinc-200/70 bg-zinc-50/50 px-3.5 py-2 dark:border-zinc-800/55 dark:bg-zinc-900/40",
                code { class: "text-[12px] font-semibold text-zinc-800/90 dark:text-zinc-200/90", "{title}" }
            }
            div { class: "divide-y divide-zinc-100/85 dark:divide-zinc-800/45",
                for (name, ty, desc) in rows {
                    div { class: "px-3.5 py-2 transition-colors hover:bg-zinc-50/50 sm:grid sm:grid-cols-[minmax(0,13.5rem)_1fr] sm:items-baseline sm:gap-x-5 dark:hover:bg-zinc-900/35",
                        div { class: "min-w-0",
                            code { class: "break-words text-[12px] font-medium text-blue-600/95 dark:text-blue-400/90",
                                "{name}"
                            }
                            if !ty.is_empty() {
                                div {
                                    code { class: "text-[11px] text-zinc-400/90 dark:text-zinc-500/90", "{ty}" }
                                }
                            }
                        }
                        p { class: "mt-0.5 text-[12.5px] leading-relaxed text-zinc-600/90 sm:mt-0 dark:text-zinc-400/85",
                            "{desc}"
                        }
                    }
                }
            }
        }
    }
}

/// Lightweight Rust/RSX tokenizer for `CodeBlock`.
fn highlight(src: &str) -> Vec<(Option<&'static str>, String)> {
    const KEYWORDS: [&str; 20] = [
        "let", "mut", "move", "for", "in", "if", "else", "fn", "pub", "use", "match", "return",
        "async", "await", "impl", "const", "enum", "struct", "true", "false",
    ];
    const PRIMITIVES: [&str; 9] = [
        "usize", "u8", "u32", "u64", "f64", "i32", "i64", "bool", "str",
    ];

    fn flush(out: &mut Vec<(Option<&'static str>, String)>, plain: &mut String) {
        if !plain.is_empty() {
            out.push((None, std::mem::take(plain)));
        }
    }

    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            flush(&mut out, &mut plain);
            let mut s = String::new();
            while i < chars.len() && chars[i] != '\n' {
                s.push(chars[i]);
                i += 1;
            }
            out.push((Some("code-com"), s));
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            flush(&mut out, &mut plain);
            let mut s = String::from("/*");
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    s.push_str("*/");
                    i += 2;
                    break;
                }
                s.push(chars[i]);
                i += 1;
            }
            out.push((Some("code-com"), s));
        } else if c == '"' {
            flush(&mut out, &mut plain);
            let mut s = String::from('"');
            i += 1;
            while i < chars.len() {
                let ch = chars[i];
                s.push(ch);
                i += 1;
                if ch == '\\' && i < chars.len() {
                    s.push(chars[i]);
                    i += 1;
                } else if ch == '"' {
                    break;
                }
            }
            out.push((Some("code-str"), s));
        } else if c.is_ascii_digit() {
            flush(&mut out, &mut plain);
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || "._".contains(chars[i])) {
                s.push(chars[i]);
                i += 1;
            }
            out.push((Some("code-num"), s));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                i += 1;
            }
            let is_prop = chars.get(i) == Some(&':') && chars.get(i + 1) != Some(&':');
            let class = if KEYWORDS.contains(&s.as_str()) {
                Some("code-kw")
            } else if PRIMITIVES.contains(&s.as_str())
                || s.chars().next().is_some_and(|f| f.is_ascii_uppercase())
            {
                Some("code-ty")
            } else if is_prop {
                Some("code-prop")
            } else {
                None
            };
            match class {
                Some(cl) => {
                    flush(&mut out, &mut plain);
                    out.push((Some(cl), s));
                }
                None => plain.push_str(&s),
            }
        } else if c.is_whitespace() {
            plain.push(c);
            i += 1;
        } else {
            flush(&mut out, &mut plain);
            let mut s = String::new();
            while i < chars.len()
                && !chars[i].is_whitespace()
                && !chars[i].is_ascii_alphanumeric()
                && chars[i] != '_'
                && chars[i] != '"'
                && !(chars[i] == '/' && matches!(chars.get(i + 1), Some(&'/') | Some(&'*')))
            {
                s.push(chars[i]);
                i += 1;
            }
            out.push((Some("code-pun"), s));
        }
    }
    flush(&mut out, &mut plain);
    out
}

/// Syntax-highlighted Rust/RSX panel.
#[component]
fn CodeBlock(code: String) -> Element {
    rsx! {
        pre { class: "overflow-x-auto p-4 text-[12.5px] leading-[1.65]",
            code { class: "font-mono",
                for (class, text) in highlight(&code) {
                    if let Some(cl) = class {
                        span { class: cl, "{text}" }
                    } else {
                        "{text}"
                    }
                }
            }
        }
    }
}
