//! Gallery-matched dark operations theme. One CSS const injected per window.
//!
//! Shares the gallery's dark zinc palette (`#09090B` canvas, `#18181B` cards,
//! `#27272A` hairline borders, dot-grid drop surfaces, square `2px` accent
//! nodes, and refined 1px neutral drag-overlay elevation).

pub const STYLE: &str = r#"
    * { box-sizing: border-box; }
    :root {
        color-scheme: dark;
        --bg: #09090B;
        --surface: rgba(24, 24, 27, 0.92);
        --surface-solid: #18181B;
        --line: #27272A;
        --line-hover: #3F3F46;
        --line-subtle: rgba(255, 255, 255, 0.08);
        --ink: #FAFAFA;
        --ink-soft: #E4E4E7;
        --muted: #A1A1AA;
        --muted-soft: #71717A;
        --blue: #3B82F6;
        --emerald: #10B981;
        --violet: #8B5CF6;
        --amber: #F59E0B;
        --rose: #F43F5E;
        --sky: #0EA5E9;
        --teal: #14B8A6;
        background: var(--bg);
    }
    body {
        margin: 0;
        height: 100vh;
        font-family: 'Inter', ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif;
        color: var(--ink);
        background: var(--bg);
        -webkit-font-smoothing: antialiased;
        text-rendering: optimizeLegibility;
        user-select: none;
        -webkit-user-select: none;
        overflow: hidden;
    }
    ::-webkit-scrollbar { width: 8px; height: 8px; }
    ::-webkit-scrollbar-track { background: transparent; }
    ::-webkit-scrollbar-thumb {
        background: rgba(161, 161, 170, 0.28);
        border-radius: 2px;
        border: 2px solid transparent;
        background-clip: padding-box;
    }
    ::-webkit-scrollbar-thumb:hover {
        background: rgba(161, 161, 170, 0.48);
        border-radius: 2px;
        border: 2px solid transparent;
        background-clip: padding-box;
    }
    .chrome {
        display: flex;
        flex-direction: column;
        gap: 12px;
        padding: 14px;
        height: 100vh;
    }

    /* ---- header ---------------------------------------------------- */
    .chrome-head {
        display: flex;
        align-items: center;
        gap: 10px;
        padding-bottom: 11px;
        border-bottom: 1px solid var(--line);
    }
    .brand-group {
        display: flex;
        align-items: center;
        gap: 9px;
    }
    .brand-logo {
        display: grid;
        place-items: center;
        width: 24px;
        height: 24px;
        flex-shrink: 0;
    }
    .brand {
        font-size: 13.5px;
        font-weight: 600;
        letter-spacing: -0.015em;
        color: var(--ink);
    }
    .brand-sub {
        font-family: 'Geist Mono', ui-monospace, 'SFMono-Regular', Menlo, monospace;
        font-size: 11px;
        color: var(--muted-soft);
        background: var(--surface-solid);
        border: 1px solid var(--line);
        border-radius: 5px;
        padding: 1px 6px;
    }
    .status-pill {
        margin-left: auto;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-family: 'Geist Mono', ui-monospace, 'SFMono-Regular', Menlo, monospace;
        font-size: 11px;
        color: var(--muted);
        border: 1px solid var(--line);
        border-radius: 6px;
        padding: 4px 8px;
        background: var(--surface-solid);
    }
    .status-node {
        width: 6px;
        height: 6px;
        border-radius: 2px;
        background: var(--emerald);
        flex-shrink: 0;
    }
    button.spawn {
        font: inherit;
        font-size: 12px;
        font-weight: 500;
        color: #09090B;
        padding: 5px 11px;
        border: 1px solid #F4F4F5;
        border-radius: 7px;
        background: #F4F4F5;
        cursor: pointer;
        transition: background 150ms ease, border-color 150ms ease, transform 150ms ease;
    }
    button.spawn:hover { border-color: #E4E4E7; background: #E4E4E7; }
    button.spawn:active { transform: scale(0.98); }
    button.spawn:focus-visible, [aria-roledescription="draggable"]:focus-visible {
        outline: 2px solid var(--blue);
        outline-offset: 2px;
    }

    /* ---- landing pad (drop zone) ------------------------------------ */
    .zone {
        flex: 1;
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
        gap: 12px;
        align-content: start;
        padding: 14px;
        border: 1px solid var(--line);
        border-radius: 12px;
        background-color: rgba(24, 24, 27, 0.32);
        background-image: radial-gradient(rgba(255, 255, 255, 0.085) 1px, transparent 1px);
        background-size: 16px 16px;
        overflow: auto;
        position: relative;
        transition: border-color 160ms ease, background-color 160ms ease;
    }
    .zone[data-active]::after {
        content: "";
        position: absolute;
        inset: 6px;
        border-radius: 8px;
        border: 1px dashed rgba(59, 130, 246, 0.5);
        pointer-events: none;
    }
    .zone[data-over] {
        border-color: rgba(59, 130, 246, 0.75);
        background-color: rgba(59, 130, 246, 0.08);
        box-shadow: inset 0 0 0 1px rgba(59, 130, 246, 0.16);
    }
    .empty {
        grid-column: 1 / -1;
        margin: auto;
        text-align: center;
        font-family: 'Geist Mono', ui-monospace, 'SFMono-Regular', Menlo, monospace;
        font-size: 11.5px;
        color: var(--muted-soft);
    }

    /* ---- widget cards ------------------------------------------------ */
    .slot { cursor: grab; }
    .slot:active { cursor: grabbing; }
    .slot[data-dragging] .widget { opacity: 0.25; }
    .widget {
        --accent: var(--blue);
        position: relative;
        border: 1px solid var(--line);
        border-radius: 10px;
        background: var(--surface);
        padding: 13px 14px;
        min-height: 142px;
        height: 100%;
        display: flex;
        flex-direction: column;
        gap: 10px;
        box-shadow: 0 1px 2px rgba(0, 0, 0, 0.35);
        overflow: hidden;
        transition: border-color 150ms ease, background-color 150ms ease;
    }
    .slot:hover .widget {
        border-color: var(--line-hover);
        background: #1C1C20;
    }
    .widget[data-kind="sparkline"] { --accent: var(--blue); }
    .widget[data-kind="stopwatch"] { --accent: var(--amber); }
    .widget[data-kind="ring"]      { --accent: var(--emerald); }
    .widget[data-kind="pulse"]     { --accent: var(--rose); }
    .widget[data-kind="bars"]      { --accent: var(--sky); }
    .widget[data-kind="area"]      { --accent: var(--violet); }
    .widget[data-kind="radar"]     { --accent: var(--teal); }

    .widget-head {
        display: flex;
        align-items: center;
        gap: 8px;
    }
    .widget-node {
        width: 7px;
        height: 7px;
        border-radius: 2px;
        background: var(--accent);
        flex-shrink: 0;
    }
    .widget-title {
        font-size: 12.5px;
        font-weight: 500;
        letter-spacing: -0.01em;
        color: var(--ink-soft);
    }
    .widget-grip {
        margin-left: auto;
        color: var(--muted-soft);
        opacity: 0.65;
        display: grid;
        place-items: center;
        transition: opacity 150ms ease, color 150ms ease;
    }
    .slot:hover .widget-grip {
        opacity: 1;
        color: var(--muted);
    }
    .widget-body {
        flex: 1;
        display: flex;
        flex-direction: column;
        justify-content: space-between;
        gap: 8px;
        color: var(--accent);
    }
    .spark, .ecg, .bars, .area, .radar { width: 100%; height: 68px; }
    .ring { width: 68px; height: 68px; }
    .ring-track, .chart-grid { stroke: rgba(255, 255, 255, 0.10); stroke-width: 0.85; }
    .chart-bar { fill: currentColor; opacity: 0.88; }
    .area-fill, .radar-fill { fill: currentColor; opacity: 0.16; }
    .area-line, .radar-line { fill: none; stroke: currentColor; stroke-width: 1.7; }
    .radar-spoke { stroke: rgba(255, 255, 255, 0.08); stroke-width: 0.8; }
    .clock {
        font-family: 'Geist Mono', ui-monospace, 'SFMono-Regular', Menlo, monospace;
        font-size: 31px;
        font-weight: 500;
        letter-spacing: -0.03em;
        font-variant-numeric: tabular-nums;
        color: var(--ink);
    }
    .widget[data-kind="stopwatch"] .widget-body { justify-content: center; gap: 6px; }
    .readout {
        font-family: 'Geist Mono', ui-monospace, 'SFMono-Regular', Menlo, monospace;
        font-size: 11px;
        color: var(--muted);
        font-variant-numeric: tabular-nums;
    }

    /* ---- the ghost ----------------------------------------------------
       Matches the gallery's dark floating overlay: crisp 1px neutral border
       and elevated shadow, keeping the widget live mid-flight. */
    .ghost .widget {
        border-color: rgba(82, 82, 91, 0.9);
        background: var(--surface-solid);
        box-shadow:
            0 16px 36px -8px rgba(0, 0, 0, 0.72),
            0 2px 8px rgba(0, 0, 0, 0.42);
    }
"#;
