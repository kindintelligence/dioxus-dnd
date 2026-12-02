//! Refined dark telemetry theme for the multi-window desktop showcase.
//!
//! Shares the gallery's dark zinc palette (`#09090B` canvas, `#111114` cards,
//! hairline `#222226` borders, restrained typography, muted accents inside
//! data visualizations, and crisp drag-overlay elevation).

pub const STYLE: &str = r#"
    * { box-sizing: border-box; }
    :root {
        color-scheme: dark;
        --bg: #09090B;
        --surface: #111114;
        --surface-hover: #151519;
        --surface-elevated: #18181C;
        --line: rgba(255, 255, 255, 0.08);
        --line-strong: rgba(255, 255, 255, 0.14);
        --line-subtle: rgba(255, 255, 255, 0.05);
        --ink: #F4F4F5;
        --ink-soft: #D4D4D8;
        --muted: #8E8E98;
        --muted-soft: #63636E;
        --blue: #60A5FA;
        --emerald: #34D399;
        --violet: #A78BFA;
        --amber: #FBBF24;
        --rose: #FB7185;
        --sky: #38BDF8;
        --teal: #2DD4BF;
        background: var(--bg);
    }
    body {
        margin: 0;
        height: 100vh;
        font-family: -apple-system, BlinkMacSystemFont, 'Inter', 'SF Pro Text', 'Segoe UI', sans-serif;
        color: var(--ink);
        background: var(--bg);
        -webkit-font-smoothing: antialiased;
        text-rendering: optimizeLegibility;
        user-select: none;
        -webkit-user-select: none;
        overflow: hidden;
    }
    ::-webkit-scrollbar { width: 6px; height: 6px; }
    ::-webkit-scrollbar-track { background: transparent; }
    ::-webkit-scrollbar-thumb {
        background: rgba(161, 161, 170, 0.22);
        border-radius: 999px;
    }
    ::-webkit-scrollbar-thumb:hover {
        background: rgba(161, 161, 170, 0.4);
    }
    .chrome {
        display: flex;
        flex-direction: column;
        gap: 10px;
        padding: 12px 14px 14px;
        height: 100vh;
    }

    /* ---- header ---------------------------------------------------- */
    .chrome-head {
        display: flex;
        align-items: center;
        gap: 10px;
        padding-bottom: 10px;
        border-bottom: 1px solid var(--line);
    }
    .brand-group {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }
    .brand-logo {
        display: grid;
        place-items: center;
        width: 18px;
        height: 18px;
        flex-shrink: 0;
        opacity: 0.92;
    }
    .brand {
        font-size: 12px;
        font-weight: 500;
        letter-spacing: -0.01em;
        color: var(--ink-soft);
    }
    .brand-sep {
        color: var(--muted-soft);
        font-size: 11px;
        opacity: 0.6;
    }
    .brand-sub {
        font-size: 11px;
        font-weight: 400;
        color: var(--muted-soft);
        letter-spacing: 0;
    }
    .status-pill {
        margin-left: auto;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: 11px;
        font-weight: 400;
        font-variant-numeric: tabular-nums;
        color: var(--muted);
        padding: 3px 6px;
    }
    .status-node {
        width: 6px;
        height: 6px;
        border-radius: 1.5px;
        background: var(--emerald);
        flex-shrink: 0;
    }
    button.spawn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        font: inherit;
        font-size: 11px;
        font-weight: 500;
        color: var(--ink-soft);
        padding: 4px 9px;
        border: 1px solid var(--line-strong);
        border-radius: 6px;
        background: var(--surface);
        cursor: pointer;
        transition: background 140ms ease, border-color 140ms ease, color 140ms ease;
    }
    button.spawn:hover {
        border-color: rgba(255, 255, 255, 0.22);
        background: var(--surface-elevated);
        color: var(--ink);
    }
    button.spawn:active { transform: scale(0.98); }
    button.spawn:focus-visible, [aria-roledescription="draggable"]:focus-visible {
        outline: 1.5px solid var(--blue);
        outline-offset: 2px;
    }

    /* ---- landing pad (drop zone) ------------------------------------ */
    .zone {
        flex: 1;
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(188px, 1fr));
        gap: 10px;
        align-content: start;
        padding: 12px;
        border: 1px solid var(--line);
        border-radius: 10px;
        background-color: rgba(17, 17, 20, 0.42);
        background-image: radial-gradient(rgba(255, 255, 255, 0.048) 1px, transparent 1px);
        background-size: 16px 16px;
        overflow: auto;
        position: relative;
        transition: border-color 160ms ease, background-color 160ms ease, box-shadow 160ms ease;
    }
    .zone[data-active]::after {
        content: "";
        position: absolute;
        inset: 6px;
        border-radius: 7px;
        border: 1px dashed rgba(96, 165, 250, 0.35);
        pointer-events: none;
    }
    .zone[data-over] {
        border-color: rgba(96, 165, 250, 0.65);
        background-color: rgba(59, 130, 246, 0.06);
        box-shadow: inset 0 0 0 1px rgba(96, 165, 250, 0.18);
    }
    .empty {
        grid-column: 1 / -1;
        margin: auto;
        text-align: center;
        font-size: 11.5px;
        font-weight: 400;
        color: var(--muted-soft);
    }

    /* ---- widget cards ------------------------------------------------ */
    .slot { cursor: grab; }
    .slot:active { cursor: grabbing; }
    .slot[data-dragging] .widget {
        opacity: 0.28;
        border-style: dashed;
        box-shadow: none;
    }
    .widget {
        --accent: var(--blue);
        position: relative;
        border: 1px solid var(--line);
        border-radius: 9px;
        background: var(--surface);
        padding: 11px 12px 10px;
        min-height: 136px;
        height: 100%;
        display: flex;
        flex-direction: column;
        gap: 6px;
        box-shadow: 0 1px 2px rgba(0, 0, 0, 0.32);
        overflow: hidden;
        transition: border-color 140ms ease, background-color 140ms ease, opacity 140ms ease;
    }
    .slot:hover .widget {
        border-color: var(--line-strong);
        background: var(--surface-hover);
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
        justify-content: space-between;
        gap: 8px;
    }
    .widget-title {
        font-size: 11px;
        font-weight: 400;
        letter-spacing: 0;
        color: var(--muted);
    }
    .widget-grip {
        color: var(--muted-soft);
        opacity: 0.35;
        display: grid;
        place-items: center;
        transition: opacity 140ms ease, color 140ms ease;
    }
    .slot:hover .widget-grip {
        opacity: 0.9;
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

    /* ---- unified metric header inside each chart -------------------- */
    .metric-row {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 8px;
    }
    .metric-primary {
        display: inline-flex;
        align-items: baseline;
        gap: 3px;
        font-variant-numeric: tabular-nums;
    }
    .metric-val {
        font-size: 17px;
        font-weight: 500;
        letter-spacing: -0.02em;
        line-height: 1.1;
        color: var(--ink);
    }
    .metric-unit {
        font-size: 11px;
        font-weight: 400;
        color: var(--muted-soft);
    }
    .metric-meta {
        font-size: 10.5px;
        font-weight: 400;
        color: var(--muted-soft);
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
    }

    /* ---- chart SVGs ------------------------------------------------- */
    .chart-svg {
        width: 100%;
        height: 58px;
        display: block;
        overflow: visible;
    }
    .chart-svg-clip {
        overflow: hidden;
    }
    .chart-grid {
        stroke: rgba(255, 255, 255, 0.06);
        stroke-width: 1;
        stroke-dasharray: 2 3;
    }
    .chart-baseline {
        stroke: rgba(255, 255, 255, 0.08);
        stroke-width: 1;
    }
    .chart-bar-track {
        fill: rgba(255, 255, 255, 0.035);
    }
    .chart-bar {
        fill: currentColor;
        opacity: 0.85;
    }
    .area-line, .radar-line {
        fill: none;
        stroke: currentColor;
        stroke-width: 1.4;
    }
    .radar-fill {
        fill: currentColor;
        opacity: 0.14;
    }
    .radar-ring {
        fill: none;
        stroke: rgba(255, 255, 255, 0.075);
        stroke-width: 0.8;
    }
    .radar-spoke {
        stroke: rgba(255, 255, 255, 0.06);
        stroke-width: 0.75;
    }

    /* ---- deploy ring + stage breakdown ------------------------------ */
    .split-viz {
        display: flex;
        align-items: center;
        gap: 12px;
        height: 58px;
    }
    .ring-svg {
        width: 52px;
        height: 52px;
        flex-shrink: 0;
        display: block;
    }
    .ring-track {
        stroke: rgba(255, 255, 255, 0.08);
    }
    .stage-list {
        flex: 1;
        display: flex;
        flex-direction: column;
        gap: 5px;
        min-width: 0;
    }
    .stage-item {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 6px;
        font-size: 10px;
        font-weight: 400;
        color: var(--muted-soft);
    }
    .stage-item[data-state="active"] {
        color: var(--ink-soft);
    }
    .stage-item[data-state="done"] {
        color: var(--muted);
    }
    .stage-bar-wrap {
        flex: 1;
        height: 2px;
        border-radius: 99px;
        background: rgba(255, 255, 255, 0.07);
        overflow: hidden;
    }
    .stage-bar-fill {
        height: 100%;
        border-radius: 99px;
        background: var(--emerald);
    }
    .stage-name {
        width: 34px;
        flex-shrink: 0;
    }

    /* ---- radar split layout ----------------------------------------- */
    .radar-svg {
        width: 60px;
        height: 56px;
        flex-shrink: 0;
        display: block;
    }
    .axis-grid {
        flex: 1;
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 4px 10px;
        min-width: 0;
    }
    .axis-cell {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        font-size: 10px;
        font-weight: 400;
        font-variant-numeric: tabular-nums;
    }
    .axis-key { color: var(--muted-soft); }
    .axis-num { color: var(--muted); }

    /* ---- mission clock cadence bar ---------------------------------- */
    .clock-footer {
        display: flex;
        flex-direction: column;
        gap: 6px;
        margin-top: auto;
    }
    .clock-ticks {
        display: grid;
        grid-template-columns: repeat(20, minmax(0, 1fr));
        gap: 3px;
        height: 20px;
        align-items: end;
    }
    .clock-tick {
        border-radius: 1.5px;
        background: rgba(255, 255, 255, 0.08);
        transition: background-color 90ms linear, height 90ms linear;
    }
    .clock-tick[data-lit] {
        background: rgba(251, 191, 36, 0.42);
    }
    .clock-tick[data-head] {
        background: var(--amber);
    }
    .clock-scale {
        display: flex;
        justify-content: space-between;
        font-size: 9.5px;
        font-weight: 400;
        color: var(--muted-soft);
        font-variant-numeric: tabular-nums;
    }

    /* ---- the ghost ----------------------------------------------------
       Matches the gallery's dark floating overlay: crisp 1px neutral border
       and elevated shadow, keeping the widget live mid-flight. */
    .ghost .widget {
        border-color: rgba(255, 255, 255, 0.18);
        background: var(--surface-elevated);
        box-shadow:
            0 18px 40px -10px rgba(0, 0, 0, 0.8),
            0 2px 8px rgba(0, 0, 0, 0.48);
    }
"#;
