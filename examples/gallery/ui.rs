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

/// Shared `SortableList` rail container and `[data-sortable-item]` divider, hover, and dragging classes.
pub const SORTABLE_RAIL: &str = "relative overflow-hidden rounded-lg border border-zinc-200/80 bg-white/95 shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/80 dark:bg-zinc-900/90 dark:shadow-none [&>[data-sortable-item]]:bg-white [&>[data-sortable-item]]:transition-colors dark:[&>[data-sortable-item]]:bg-zinc-900 [&>[data-sortable-item]+[data-sortable-item]]:border-t [&>[data-sortable-item]+[data-sortable-item]]:border-zinc-100/90 dark:[&>[data-sortable-item]+[data-sortable-item]]:border-zinc-800/70 [&>[data-sortable-item]:hover]:bg-zinc-50 dark:[&>[data-sortable-item]:hover]:bg-zinc-800/50 [&>[data-sortable-item][data-dragging]]:relative [&>[data-sortable-item][data-dragging]]:z-10 [&>[data-sortable-item][data-dragging]]:bg-zinc-100 [&>[data-sortable-item][data-dragging]]:shadow-[0_6px_18px_-6px_rgba(9,9,11,0.16)] dark:[&>[data-sortable-item][data-dragging]]:bg-zinc-800 dark:[&>[data-sortable-item][data-dragging]]:shadow-[0_8px_22px_-6px_rgba(0,0,0,0.65)]";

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
  inset-inline-start: var(--tree-line-x, 12px);
  inset-inline-end: 8px;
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
.dnd-tree-row[data-intent="after"][data-target-depth="0"]::after { inset-inline-start: 20px; }
.dnd-tree-row[data-intent="after"][data-target-depth="1"]::after { inset-inline-start: 36px; }
.dnd-tree-row[data-intent="after"][data-target-depth="2"]::after { inset-inline-start: 52px; }
.dnd-tree-row[data-intent="after"][data-target-depth="3"]::after { inset-inline-start: 68px; }
.dnd-tree-row[data-intent="after"][data-target-depth="4"]::after { inset-inline-start: 84px; }
.dnd-tree-row[data-intent="after"][data-target-depth="5"]::after { inset-inline-start: 100px; }
.dnd-tree-row[data-rejected],
[data-sortable-group][data-rejected],
.dnd-rejectable[data-rejected] {
  background: rgba(244, 63, 94, 0.08);
  border-color: rgba(244, 63, 94, 0.65);
  box-shadow: inset 0 0 0 1px rgba(244, 63, 94, 0.35);
}
.dnd-rejectable .dnd-rejected-badge {
  display: none;
}
.dnd-rejectable[data-rejected] .dnd-rejected-badge {
  display: inline;
}
.dnd-sortable-item[data-edge] {
  position: relative;
}
.dnd-sortable-item[data-edge="top"]:not([data-dragging])::before,
.dnd-sortable-item[data-edge="bottom"]:not([data-dragging])::after {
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
.dnd-sortable-item[data-edge="top"]:not([data-dragging])::before {
  top: -5px;
}
.dnd-sortable-item[data-edge="bottom"]:not([data-dragging])::after {
  bottom: -5px;
}
.dnd-sprint-col {
  border-radius: 0 0 0.75rem 0.75rem;
}
.dnd-sprint-col > [data-sortable-item] {
  position: relative;
  border-radius: 0.5rem;
}
.dnd-sprint-col > [data-sortable-item][data-dragging],
.dnd-sprint-board:has([data-sortable-item][data-dragging][data-selected]) .dnd-sprint-col > [data-sortable-item][data-selected] {
  opacity: 0 !important;
}
.dnd-sprint-col > [data-sortable-item][data-selected] > div {
  border-color: rgba(37, 99, 235, 0.55);
  background: rgba(239, 246, 255, 0.9);
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-sprint-col > [data-sortable-item][data-selected] > div {
    border-color: rgba(96, 165, 250, 0.55);
    background: rgba(23, 37, 84, 0.55);
  }
}
html.dark .dnd-sprint-col > [data-sortable-item][data-selected] > div {
  border-color: rgba(96, 165, 250, 0.55);
  background: rgba(23, 37, 84, 0.55);
}
.dnd-sprint-col-edge > [data-sortable-item][data-edge="top"]:not([data-dragging])::before,
.dnd-sprint-col-edge > [data-sortable-item][data-edge="bottom"]:not([data-dragging])::after {
  content: "";
  position: absolute;
  inset-inline: 4px;
  height: 2px;
  background: var(--dnd-tree-line);
  border-radius: 1px;
  pointer-events: none;
  z-index: 20;
}
.dnd-sprint-col-edge > [data-sortable-item][data-edge="top"]:not([data-dragging])::before {
  top: -5px;
}
.dnd-sprint-col-edge > [data-sortable-item][data-edge="bottom"]:not([data-dragging])::after {
  bottom: -5px;
}
.dnd-itinerary-stop {
  position: relative;
}
.dnd-itinerary-stop[data-dragging],
.dnd-itinerary-idea[data-dragging],
.dnd-reading-card[data-dragging] {
  opacity: 0.34 !important;
  border-style: dashed !important;
  box-shadow: none !important;
}
.dnd-itinerary-stop[data-edge="top"]:not([data-dragging])::before,
.dnd-itinerary-stop[data-edge="bottom"]:not([data-dragging])::after {
  content: "";
  position: absolute;
  left: 4px;
  right: 4px;
  height: 2.5px;
  background: #2563EB;
  border-radius: 9999px;
  box-shadow: 0 0 8px rgba(37, 99, 235, 0.45);
  pointer-events: none;
  z-index: 20;
}
.dnd-itinerary-stop[data-edge="top"]:not([data-dragging])::before {
  top: -5px;
}
.dnd-itinerary-stop[data-edge="bottom"]:not([data-dragging])::after {
  bottom: -5px;
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-itinerary-stop[data-edge="top"]:not([data-dragging])::before,
  :root:not(.light) .dnd-itinerary-stop[data-edge="bottom"]:not([data-dragging])::after {
    background: #60A5FA;
    box-shadow: 0 0 10px rgba(96, 165, 250, 0.55);
  }
}
html.dark .dnd-itinerary-stop[data-edge="top"]:not([data-dragging])::before,
html.dark .dnd-itinerary-stop[data-edge="bottom"]:not([data-dragging])::after {
  background: #60A5FA;
  box-shadow: 0 0 10px rgba(96, 165, 250, 0.55);
}
.dnd-reading-shelf {
  min-height: 218px;
}
.dnd-mailbox-list:has(> li[data-dragging][data-selected]) > li[data-selected] {
  opacity: 0.4;
}
.dnd-mail-ghost {
  pointer-events: none;
  position: relative;
  width: 264px;
  border-radius: 0.5rem;
  border: 1px solid rgba(228, 228, 231, 0.95);
  background: #FFFFFF;
  color: #18181B;
  box-shadow:
    0 14px 32px -8px rgba(9, 9, 11, 0.2),
    0 2px 6px rgba(9, 9, 11, 0.06);
}
.dnd-mail-ghost-stack::before {
  content: "";
  position: absolute;
  inset: 5px -5px -5px 5px;
  border-radius: 0.5rem;
  border: 1px solid rgba(228, 228, 231, 0.9);
  background: #F4F4F5;
  z-index: -1;
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-mail-ghost {
    border-color: rgba(63, 63, 70, 0.95);
    background: #18181B;
    color: #F4F4F5;
    box-shadow:
      0 16px 36px -8px rgba(0, 0, 0, 0.8),
      0 2px 6px rgba(0, 0, 0, 0.45);
  }
  :root:not(.light) .dnd-mail-ghost-stack::before {
    border-color: rgba(63, 63, 70, 0.75);
    background: #111114;
  }
}
html.dark .dnd-mail-ghost {
  border-color: rgba(63, 63, 70, 0.95);
  background: #18181B;
  color: #F4F4F5;
  box-shadow:
    0 16px 36px -8px rgba(0, 0, 0, 0.8),
    0 2px 6px rgba(0, 0, 0, 0.45);
}
html.dark .dnd-mail-ghost-stack::before {
  border-color: rgba(63, 63, 70, 0.75);
  background: #111114;
}
.dnd-tabs-rail > [data-sortable-item][data-dragging] {
  position: relative;
  z-index: 25;
  background: #FFFFFF;
  box-shadow:
    inset 0 0 0 1px rgba(24, 24, 27, 0.14),
    0 6px 18px -4px rgba(9, 9, 11, 0.2);
}
.dnd-tabs-rail > [data-sortable-item][data-dragging] .dnd-tab-item {
  background: transparent;
  border-color: transparent;
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-tabs-rail > [data-sortable-item][data-dragging] {
    background: #1F1F24;
    box-shadow:
      inset 0 0 0 1px rgba(255, 255, 255, 0.16),
      0 8px 22px -4px rgba(0, 0, 0, 0.8);
  }
}
html.dark .dnd-tabs-rail > [data-sortable-item][data-dragging] {
  background: #1F1F24;
  box-shadow:
    inset 0 0 0 1px rgba(255, 255, 255, 0.16),
    0 8px 22px -4px rgba(0, 0, 0, 0.8);
}
.dnd-photo-tile {
  z-index: 1;
}
.dnd-photo-tile > div {
  transition: transform 160ms ease, box-shadow 160ms ease;
}
.dnd-photo-tile[data-dragging] {
  z-index: 25;
}
.dnd-photo-tile[data-dragging] > div {
  transform: scale(1.03);
  box-shadow:
    0 0 0 2px rgba(255, 255, 255, 0.9),
    0 18px 36px -8px rgba(0, 0, 0, 0.68);
}
.dnd-podcast-wrap {
  position: relative;
}
.dnd-podcast-fade {
  pointer-events: none;
  position: absolute;
  left: 1px;
  right: 12px;
  bottom: 0;
  height: 30px;
  border-radius: 0 0 8px 8px;
  background: linear-gradient(to bottom, rgba(255, 255, 255, 0), rgba(250, 250, 250, 0.94));
  z-index: 15;
}
.dnd-podcast-rail > [data-sortable-item][data-dragging] {
  position: relative;
  z-index: 20;
  box-shadow:
    inset 0 0 0 1px rgba(24, 24, 27, 0.14),
    0 8px 22px -6px rgba(9, 9, 11, 0.22);
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-podcast-fade {
    background: linear-gradient(to bottom, rgba(9, 9, 11, 0), rgba(9, 9, 11, 0.94));
  }
  :root:not(.light) .dnd-podcast-rail > [data-sortable-item][data-dragging] {
    box-shadow:
      inset 0 0 0 1px rgba(255, 255, 255, 0.16),
      0 10px 26px -6px rgba(0, 0, 0, 0.8);
  }
}
html.dark .dnd-podcast-fade {
  background: linear-gradient(to bottom, rgba(9, 9, 11, 0), rgba(9, 9, 11, 0.94));
}
html.dark .dnd-podcast-rail > [data-sortable-item][data-dragging] {
  box-shadow:
    inset 0 0 0 1px rgba(255, 255, 255, 0.16),
    0 10px 26px -6px rgba(0, 0, 0, 0.8);
}
.dnd-table {
  --dnd-table-divider: rgba(228, 228, 231, 0.8);
  --dnd-table-accent: #2563EB;
  --dnd-table-accent-tint: rgba(37, 99, 235, 0.06);
  --dnd-table-slot-bg: rgba(244, 244, 245, 0.72);
  --dnd-table-slot-border: rgba(161, 161, 170, 0.45);
  width: 100%;
  min-width: 540px;
  table-layout: fixed;
  border-collapse: separate;
  border-spacing: 0;
}
@media (max-width: 640px) {
  .dnd-table {
    min-width: 440px;
  }
  .dnd-table th:not(:first-child),
  .dnd-table td:not(:first-child) {
    padding-left: 8px;
    padding-right: 8px;
  }
  .dnd-tab-item {
    padding-left: 9px;
    padding-right: 9px;
    font-size: 11.5px;
  }
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-table {
    --dnd-table-divider: rgba(39, 39, 42, 0.85);
    --dnd-table-accent: #3B82F6;
    --dnd-table-accent-tint: rgba(59, 130, 246, 0.12);
    --dnd-table-slot-bg: rgba(39, 39, 42, 0.42);
    --dnd-table-slot-border: rgba(113, 113, 122, 0.45);
  }
}
html.dark .dnd-table {
  --dnd-table-divider: rgba(39, 39, 42, 0.85);
  --dnd-table-accent: #3B82F6;
  --dnd-table-accent-tint: rgba(59, 130, 246, 0.12);
  --dnd-table-slot-bg: rgba(39, 39, 42, 0.42);
  --dnd-table-slot-border: rgba(113, 113, 122, 0.45);
}
.dnd-table th,
.dnd-table td {
  vertical-align: middle;
  white-space: nowrap;
}
.dnd-table thead th {
  border-bottom: 1px solid var(--dnd-table-divider);
}
.dnd-table-body > tr > td {
  border-bottom: 1px solid var(--dnd-table-divider);
}
.dnd-table-body > tr:last-child:not([data-dnd-motion]) > td {
  border-bottom-color: transparent;
}
.dnd-table-live > tr[data-dragging],
.dnd-table-live:has(> tr[data-dragging][data-selected]) > tr[data-selected] {
  background: var(--dnd-table-slot-bg) !important;
  box-shadow: inset 0 0 0 1px var(--dnd-table-slot-border);
}
.dnd-table-live > tr[data-dragging] > td,
.dnd-table-live:has(> tr[data-dragging][data-selected]) > tr[data-selected] > td {
  opacity: 0 !important;
}
.dnd-table-edge > tr[data-dragging],
.dnd-table-edge:has(> tr[data-dragging][data-selected]) > tr[data-selected] {
  opacity: 0.38 !important;
}
.dnd-table-edge > tr[data-edge="top"]:not([data-dragging]) > td {
  box-shadow: inset 0 2px 0 0 var(--dnd-table-accent);
}
.dnd-table-edge > tr[data-edge="bottom"]:not([data-dragging]) > td {
  box-shadow: inset 0 -2px 0 0 var(--dnd-table-accent);
}
.dnd-table thead th[data-sortable-item] {
  position: relative;
}
.dnd-table thead th[data-over]:not([data-dragging]) {
  background: var(--dnd-table-accent-tint);
}
.dnd-table thead th[data-edge="left"]:not([data-dragging])::before,
.dnd-table thead th[data-edge="right"]:not([data-dragging])::after {
  content: "";
  position: absolute;
  top: 5px;
  bottom: 5px;
  width: 2px;
  background: var(--dnd-table-accent);
  border-radius: 9999px;
  pointer-events: none;
  z-index: 20;
}
.dnd-table thead th[data-edge="left"]:not([data-dragging])::before {
  left: -1px;
}
.dnd-table thead th[data-edge="right"]:not([data-dragging])::after {
  right: -1px;
}
.dnd-table-row-ghost {
  pointer-events: none;
  position: relative;
  overflow: hidden;
  box-sizing: border-box;
  border-radius: 8px;
  border: 1px solid rgba(24, 24, 27, 0.14);
  background: #FFFFFF;
  box-shadow:
    0 14px 32px -8px rgba(9, 9, 11, 0.2),
    0 2px 6px rgba(9, 9, 11, 0.06);
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-table-row-ghost {
    border-color: rgba(255, 255, 255, 0.15);
    background: #18181B;
    box-shadow:
      0 16px 36px -8px rgba(0, 0, 0, 0.8),
      0 2px 6px rgba(0, 0, 0, 0.45);
  }
}
html.dark .dnd-table-row-ghost {
  border-color: rgba(255, 255, 255, 0.15);
  background: #18181B;
  box-shadow:
    0 16px 36px -8px rgba(0, 0, 0, 0.8),
    0 2px 6px rgba(0, 0, 0, 0.45);
}
.dnd-th-start {
  display: flex;
  align-items: center;
  gap: 4px;
}
.dnd-th-end {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
}
.dnd-table-chip {
  max-width: 320px;
}
.dnd-table-batch-pill {
  position: absolute;
  right: 40px;
  top: 50%;
  transform: translateY(-50%);
  box-shadow: 0 2px 6px rgba(9, 9, 11, 0.2);
}
.dnd-roster-shell {
  --roster-surface: #FFFFFF;
  --roster-head-bg: #FAFAFA;
  --roster-line: rgba(228, 228, 231, 0.85);
  --roster-rail-bg: rgba(250, 250, 250, 0.72);
  --roster-weekend: rgba(250, 250, 250, 0.65);
  --roster-seg-empty: rgba(228, 228, 231, 0.92);
  --roster-seg-ot-empty: rgba(228, 228, 231, 0.55);
  --roster-over: rgba(37, 99, 235, 0.06);
  --roster-over-ring: #2563EB;
  --roster-ot-over: rgba(245, 158, 11, 0.09);
  --roster-ot-over-ring: #D97706;
  --roster-reject: rgba(244, 63, 94, 0.07);
  --roster-reject-ring: rgba(244, 63, 94, 0.65);
  display: flex;
  flex-direction: column;
  background: var(--roster-surface);
}
.dnd-roster-topbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 16px;
  border-bottom: 1px solid var(--roster-line);
}
.dnd-roster-date-title {
  font-size: 19px;
  line-height: 1.2;
  letter-spacing: -0.025em;
}
.dnd-roster-body {
  display: grid;
  grid-template-columns: 212px minmax(0, 1fr);
}
.dnd-roster-bench {
  display: flex;
  flex-direction: column;
  background: var(--roster-rail-bg);
  border-right: 1px solid var(--roster-line);
  transition: background-color 150ms ease, box-shadow 150ms ease;
}
.dnd-roster-bench[data-active] {
  background: rgba(244, 244, 245, 0.88);
}
.dnd-roster-bench[data-over] {
  background: rgba(244, 63, 94, 0.06);
  box-shadow: inset 0 0 0 1.5px rgba(244, 63, 94, 0.55);
}
.dnd-roster-bench-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 49px;
  padding: 0 12px;
  border-bottom: 1px solid var(--roster-line);
}
.dnd-roster-bench-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
}
.dnd-roster-bench-hint {
  display: none;
}
.dnd-roster-bench[data-active] .dnd-roster-bench-hint {
  display: inline-flex;
}
.dnd-roster-bench[data-active] .dnd-roster-bench-count {
  display: none;
}
.dnd-roster-bench[data-over] .dnd-roster-bench-hint {
  color: #E11D48;
}
.dnd-roster-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 8px 10px;
  cursor: grab;
  user-select: none;
  border-radius: 8px;
  border: 1px solid rgba(228, 228, 231, 0.9);
  background: #FFFFFF;
  box-shadow: 0 1px 2px rgba(9, 9, 11, 0.03);
  transition: border-color 150ms ease, background-color 150ms ease, box-shadow 150ms ease, opacity 150ms ease;
}
.dnd-roster-card:hover:not([data-disabled]) {
  border-color: transparent;
  background: rgba(244, 244, 245, 0.95);
  box-shadow: none;
}
.dnd-roster-card:active:not([data-disabled]) {
  cursor: grabbing;
}
.dnd-roster-card[data-dragging] {
  opacity: 0.3;
}
.dnd-roster-card[data-disabled] {
  opacity: 0.58;
  cursor: not-allowed;
}
.dnd-roster-card-top {
  display: flex;
  align-items: center;
  gap: 8px;
}
.dnd-roster-avatar {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  border-radius: 6px;
  background: #F4F4F5;
  color: #3F3F46;
  box-shadow: inset 0 0 0 1px rgba(228, 228, 231, 0.9);
  font-size: 9.5px;
  font-weight: 600;
  letter-spacing: 0.01em;
  text-transform: uppercase;
}
.dnd-roster-shift-card {
  position: relative;
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 6px 7px;
  border-radius: 7px;
  border: 1px solid rgba(228, 228, 231, 0.92);
  background: #FFFFFF;
  box-shadow: 0 1px 2px rgba(9, 9, 11, 0.03);
  cursor: grab;
  user-select: none;
  transition: border-color 150ms ease, background-color 150ms ease, box-shadow 150ms ease, opacity 150ms ease;
}
.dnd-roster-shift-card:active {
  cursor: grabbing;
}
.dnd-roster-shift-card[data-dragging] {
  opacity: 0.25;
}
.dnd-roster-shift-bar {
  width: 3px;
  height: 22px;
  border-radius: 1.5px;
  flex-shrink: 0;
}
.dnd-roster-shift-morning:hover {
  border-color: transparent;
  background: rgba(59, 130, 246, 0.1);
  box-shadow: none;
}
.dnd-roster-shift-evening:hover {
  border-color: transparent;
  background: rgba(139, 92, 246, 0.1);
  box-shadow: none;
}
.dnd-roster-shift-oncall:hover {
  border-color: transparent;
  background: rgba(16, 185, 129, 0.1);
  box-shadow: none;
}
.dnd-roster-shift-ot:hover {
  border-color: transparent;
  background: rgba(245, 158, 11, 0.12);
  box-shadow: none;
}
.dnd-roster-bar-track {
  display: flex;
  align-items: center;
  gap: 3px;
  height: 4px;
}
.dnd-roster-seg {
  flex: 1;
  height: 3px;
  border-radius: 1.5px;
  background: var(--roster-seg-empty);
}
.dnd-roster-seg-ot-empty {
  flex: 1;
  height: 3px;
  border-radius: 1.5px;
  background: var(--roster-seg-ot-empty);
}
.dnd-roster-seg-morning {
  background: #3B82F6;
}
.dnd-roster-seg-evening {
  background: #8B5CF6;
}
.dnd-roster-seg-oncall {
  background: repeating-linear-gradient(
    -55deg,
    #10B981,
    #10B981 2.5px,
    rgba(16, 185, 129, 0.3) 2.5px,
    rgba(16, 185, 129, 0.3) 5px
  );
}
.dnd-roster-seg-ot {
  background: #F59E0B;
}
.dnd-roster-seg-ot-oncall {
  background: repeating-linear-gradient(
    -55deg,
    #F59E0B,
    #F59E0B 2.5px,
    rgba(245, 158, 11, 0.32) 2.5px,
    rgba(245, 158, 11, 0.32) 5px
  );
}
.dnd-roster-ot-tick {
  width: 1px;
  height: 7px;
  margin: 0 1px;
  background: rgba(161, 161, 170, 0.55);
}
.dnd-roster-swatch {
  display: inline-block;
  width: 10px;
  height: 4px;
  border-radius: 1.5px;
  flex-shrink: 0;
}
.dnd-roster-rail-bar {
  width: 3px;
  height: 16px;
  border-radius: 1.5px;
  flex-shrink: 0;
}
.dnd-roster-ot-text {
  color: #D97706;
}
.dnd-roster-cal-wrap {
  display: flex;
  flex-direction: column;
  min-width: 0;
  height: 100%;
  overflow-x: auto;
}
.dnd-roster-grid {
  flex: 1;
  display: grid;
  height: 100%;
  min-height: 100%;
  grid-template-columns: 76px repeat(7, minmax(84px, 1fr));
  grid-template-rows: 49px repeat(3, minmax(110px, 1fr));
  min-width: 664px;
}
.dnd-roster-head {
  height: 49px;
  border-bottom: 1px solid var(--roster-line);
}
.dnd-roster-day-head {
  border-left: 1px solid var(--roster-line);
}
.dnd-roster-day-num {
  font-size: 14px;
  line-height: 1.2;
  letter-spacing: -0.015em;
}
.dnd-roster-today-head {
  box-shadow: inset 0 -2px 0 0 #2563EB;
}
.dnd-roster-today-text {
  color: #2563EB;
}
.dnd-roster-rail {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 6px 9px 10px;
  border-bottom: 1px solid var(--roster-line);
}
.dnd-roster-rail-last,
.dnd-roster-cell-last {
  border-bottom: none;
}
.dnd-roster-weekend {
  background: var(--roster-weekend);
}
.dnd-roster-cell {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-height: 108px;
  padding: 5px;
  border-left: 1px solid var(--roster-line);
  border-bottom: 1px solid var(--roster-line);
  transition: background-color 140ms ease, box-shadow 140ms ease;
}
.dnd-roster-cell[data-active] {
  background: rgba(37, 99, 235, 0.018);
}
.dnd-roster-cell[data-over] {
  background: var(--roster-over);
  box-shadow: inset 0 0 0 1.5px var(--roster-over-ring);
}
.dnd-roster-cell-ot[data-over] {
  background: var(--roster-ot-over);
  box-shadow: inset 0 0 0 1.5px var(--roster-ot-over-ring);
}
.dnd-roster-cell[data-rejected] {
  background: var(--roster-reject);
  box-shadow: inset 0 0 0 1.5px var(--roster-reject-ring);
}
.dnd-roster-remove {
  position: absolute;
  top: 4px;
  right: 4px;
  opacity: 0;
  color: #71717A;
  transition: opacity 120ms ease, background-color 120ms ease, color 120ms ease;
}
.dnd-roster-shift-card:hover .dnd-roster-remove,
.dnd-roster-shift-card:focus-within .dnd-roster-remove,
.dnd-roster-remove:focus-visible {
  opacity: 1;
}
.dnd-roster-remove:hover {
  color: #18181B;
  background: rgba(9, 9, 11, 0.08);
}
@media (max-width: 760px) {
  .dnd-roster-body {
    grid-template-columns: 1fr;
  }
  .dnd-roster-bench {
    border-right: none;
    border-bottom: 1px solid var(--roster-line);
  }
  .dnd-roster-bench-list {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .dnd-roster-shift-head {
    position: sticky;
    left: 0;
    z-index: 3;
    background: var(--roster-head-bg);
    box-shadow: 1px 0 0 var(--roster-line);
  }
  .dnd-roster-rail {
    position: sticky;
    left: 0;
    z-index: 2;
    background: var(--roster-surface);
    box-shadow: 1px 0 0 var(--roster-line);
  }
}
@media (prefers-color-scheme: dark) {
  :root:not(.light) .dnd-roster-shell {
    --roster-surface: #0E0E11;
    --roster-head-bg: #141417;
    --roster-line: rgba(39, 39, 42, 0.88);
    --roster-rail-bg: rgba(24, 24, 27, 0.5);
    --roster-weekend: rgba(24, 24, 27, 0.38);
    --roster-seg-empty: rgba(63, 63, 70, 0.7);
    --roster-seg-ot-empty: rgba(63, 63, 70, 0.35);
    --roster-over: rgba(59, 130, 246, 0.12);
    --roster-over-ring: #3B82F6;
    --roster-ot-over: rgba(245, 158, 11, 0.14);
    --roster-ot-over-ring: #F59E0B;
    --roster-reject: rgba(244, 63, 94, 0.14);
    --roster-reject-ring: rgba(251, 113, 133, 0.72);
    background: var(--roster-surface);
  }
  :root:not(.light) .dnd-roster-bench[data-active] {
    background: rgba(24, 24, 27, 0.85);
  }
  :root:not(.light) .dnd-roster-card {
    border-color: rgba(39, 39, 42, 0.92);
    background: #18181B;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.38);
  }
  :root:not(.light) .dnd-roster-card:hover:not([data-disabled]) {
    border-color: transparent;
    background: rgba(39, 39, 42, 0.88);
    box-shadow: none;
  }
  :root:not(.light) .dnd-roster-avatar {
    background: #27272A;
    color: #D4D4D8;
    box-shadow: inset 0 0 0 1px rgba(63, 63, 70, 0.85);
  }
  :root:not(.light) .dnd-roster-shift-card {
    border-color: rgba(39, 39, 42, 0.92);
    background: #18181B;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.38);
  }
  :root:not(.light) .dnd-roster-shift-morning:hover {
    border-color: transparent;
    background: rgba(59, 130, 246, 0.18);
    box-shadow: none;
  }
  :root:not(.light) .dnd-roster-shift-evening:hover {
    border-color: transparent;
    background: rgba(139, 92, 246, 0.18);
    box-shadow: none;
  }
  :root:not(.light) .dnd-roster-shift-oncall:hover {
    border-color: transparent;
    background: rgba(16, 185, 129, 0.18);
    box-shadow: none;
  }
  :root:not(.light) .dnd-roster-shift-ot:hover {
    border-color: transparent;
    background: rgba(245, 158, 11, 0.2);
    box-shadow: none;
  }
  :root:not(.light) .dnd-roster-ot-text {
    color: #FBBF24;
  }
  :root:not(.light) .dnd-roster-today-head {
    box-shadow: inset 0 -2px 0 0 #60A5FA;
  }
  :root:not(.light) .dnd-roster-today-text {
    color: #60A5FA;
  }
  :root:not(.light) .dnd-roster-remove {
    color: #A1A1AA;
  }
  :root:not(.light) .dnd-roster-remove:hover {
    color: #F4F4F5;
    background: rgba(255, 255, 255, 0.1);
  }
}
html.dark .dnd-roster-shell {
  --roster-surface: #0E0E11;
  --roster-head-bg: #141417;
  --roster-line: rgba(39, 39, 42, 0.88);
  --roster-rail-bg: rgba(24, 24, 27, 0.5);
  --roster-weekend: rgba(24, 24, 27, 0.38);
  --roster-seg-empty: rgba(63, 63, 70, 0.7);
  --roster-seg-ot-empty: rgba(63, 63, 70, 0.35);
  --roster-over: rgba(59, 130, 246, 0.12);
  --roster-over-ring: #3B82F6;
  --roster-ot-over: rgba(245, 158, 11, 0.14);
  --roster-ot-over-ring: #F59E0B;
  --roster-reject: rgba(244, 63, 94, 0.14);
  --roster-reject-ring: rgba(251, 113, 133, 0.72);
  background: var(--roster-surface);
}
html.dark .dnd-roster-bench[data-active] {
  background: rgba(24, 24, 27, 0.85);
}
html.dark .dnd-roster-card {
  border-color: rgba(39, 39, 42, 0.92);
  background: #18181B;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.38);
}
html.dark .dnd-roster-card:hover:not([data-disabled]) {
  border-color: transparent;
  background: rgba(39, 39, 42, 0.88);
  box-shadow: none;
}
html.dark .dnd-roster-avatar {
  background: #27272A;
  color: #D4D4D8;
  box-shadow: inset 0 0 0 1px rgba(63, 63, 70, 0.85);
}
html.dark .dnd-roster-shift-card {
  border-color: rgba(39, 39, 42, 0.92);
  background: #18181B;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.38);
}
html.dark .dnd-roster-shift-morning:hover {
  border-color: transparent;
  background: rgba(59, 130, 246, 0.18);
  box-shadow: none;
}
html.dark .dnd-roster-shift-evening:hover {
  border-color: transparent;
  background: rgba(139, 92, 246, 0.18);
  box-shadow: none;
}
html.dark .dnd-roster-shift-oncall:hover {
  border-color: transparent;
  background: rgba(16, 185, 129, 0.18);
  box-shadow: none;
}
html.dark .dnd-roster-shift-ot:hover {
  border-color: transparent;
  background: rgba(245, 158, 11, 0.2);
  box-shadow: none;
}
html.dark .dnd-roster-ot-text {
  color: #FBBF24;
}
html.dark .dnd-roster-today-head {
  box-shadow: inset 0 -2px 0 0 #60A5FA;
}
html.dark .dnd-roster-today-text {
  color: #60A5FA;
}
html.dark .dnd-roster-remove {
  color: #A1A1AA;
}
html.dark .dnd-roster-remove:hover {
  color: #F4F4F5;
  background: rgba(255, 255, 255, 0.1);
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
