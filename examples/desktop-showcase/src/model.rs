//! Shared live model: the widgets, who holds them, and how they move.
//!
//! Every widget's state is a `Signal<WidgetState>` in model-owned storage
//! shared by all windows. The drag payload is [`Widget`] - a handle, not a
//! serialized snapshot - which is exactly what the showcase demonstrates:
//! the ghost keeps rendering fresh state mid-drag because it holds the same
//! live signal every window renders from.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Mission Control's dock zone. Satellites mint their own ids.
pub const DOCK: ZoneId = ZoneId::new(1);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WidgetKind {
    Sparkline,
    Stopwatch,
    Ring,
    Pulse,
    Bars,
    Area,
    Radar,
}

impl WidgetKind {
    /// Every chart offered by the showcase, in its initial dock order.
    pub const ALL: [Self; 7] = [
        Self::Sparkline,
        Self::Stopwatch,
        Self::Ring,
        Self::Pulse,
        Self::Bars,
        Self::Area,
        Self::Radar,
    ];

    /// Stable name used for `data-kind` styling hooks and labels.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sparkline => "sparkline",
            Self::Stopwatch => "stopwatch",
            Self::Ring => "ring",
            Self::Pulse => "pulse",
            Self::Bars => "bars",
            Self::Area => "area",
            Self::Radar => "radar",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Sparkline => "Telemetry",
            Self::Stopwatch => "Mission clock",
            Self::Ring => "Deploy",
            Self::Pulse => "Crew pulse",
            Self::Bars => "Channel load",
            Self::Area => "Traffic envelope",
            Self::Radar => "Systems radar",
        }
    }
}

/// One shared state struct for every widget kind; each body reads the
/// fields it cares about. The ticker advances all of them together.
#[derive(Clone, PartialEq, Debug)]
pub struct WidgetState {
    /// 50ms ticks since creation (the stopwatch derives mm:ss.t).
    pub ticks: u64,
    /// Sparkline window, newest last, values in 0..1, capped at 60.
    pub samples: Vec<f64>,
    /// Deploy ring progress in 0..1; wraps.
    pub level: f64,
    /// Pulse readout.
    pub bpm: f64,
    /// xorshift PRNG state, so liveness needs no `rand` dependency.
    pub seed: u64,
}

impl WidgetState {
    pub fn seeded(seed: u64, level: f64) -> Self {
        // Pre-fill the sparkline so the chart reads as live telemetry from
        // the first rendered frame instead of growing from a dot.
        let samples = (0..60)
            .map(|i| 0.5 + 0.28 * (i as f64 * 0.35).sin())
            .collect();
        Self {
            ticks: 0,
            samples,
            level,
            bpm: 72.0,
            seed,
        }
    }
}

/// The drag payload: a live handle, deliberately `Copy`.
#[derive(Clone, Copy, PartialEq)]
pub struct Widget {
    pub id: u32,
    pub kind: WidgetKind,
    pub state: Signal<WidgetState>,
}

/// One open satellite window: its zone and its widget list.
#[derive(Clone, Copy, PartialEq)]
pub struct Satellite {
    pub n: u32,
    pub zone: ZoneId,
    pub widgets: Signal<Vec<Widget>>,
}

/// App-wide state created by `use_dnd_model(world, ..)`. Its
/// signals live as long as the world (while any window is open); satellite
/// scopes are reclaimed on close, while scopes for widgets cloned later are
/// retained by the world-lived `widget_scopes` signal.
#[derive(Clone)]
pub struct Model {
    pub dock: Signal<Vec<Widget>>,
    pub satellites: Signal<Vec<Satellite>>,
    /// Bumped by the `D` key; every window snaps itself to the demo layout.
    pub layout_epoch: Signal<u32>,
    widget_scopes: Signal<Vec<DndScope>>,
    satellite_scopes: Rc<RefCell<HashMap<ZoneId, DndScope>>>,
    next_id: Rc<Cell<u32>>,
    ticker_claimed: Rc<AtomicBool>,
}

impl Model {
    pub fn new() -> Self {
        let levels = [0.15, 0.40, 0.62, 0.85, 0.28, 0.54, 0.73];
        let dock = WidgetKind::ALL
            .into_iter()
            .zip(levels)
            .enumerate()
            .map(|(index, (kind, level))| {
                let id = index as u32 + 1;
                Widget {
                    id,
                    kind,
                    state: Signal::new(WidgetState::seeded(0x5EED_0000 + id as u64, level)),
                }
            })
            .collect();
        Self {
            dock: Signal::new(dock),
            satellites: Signal::new(Vec::new()),
            layout_epoch: Signal::new(0),
            widget_scopes: Signal::new(Vec::new()),
            satellite_scopes: Rc::new(RefCell::new(HashMap::new())),
            next_id: Rc::new(Cell::new(WidgetKind::ALL.len() as u32 + 1)),
            ticker_claimed: Rc::new(AtomicBool::new(false)),
        }
    }

    fn mint_id(&self) -> u32 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    pub fn new_satellite(&self, n: u32) -> Satellite {
        let zone = ZoneId::auto();
        let scope = DndScope::new();
        let satellite = scope.with(|| Satellite {
            n,
            zone,
            widgets: Signal::new(Vec::new()),
        });
        self.satellite_scopes.borrow_mut().insert(zone, scope);
        satellite
    }

    /// Return a closing satellite's widgets to the dock and reclaim its list
    /// signal as one operation. Repeated teardown is inert. Same quiescent-
    /// teardown reasoning as the desktop-multiwindow example: the sole
    /// `use_drop` callback runs after all render/event guards returned, and
    /// the captured model clone pins every scope below.
    pub fn close_satellite(&self, satellite: Satellite) -> bool {
        let retired_scope = {
            let mut scopes = self.satellite_scopes.borrow_mut();
            if !scopes.contains_key(&satellite.zone) {
                return false;
            }
            let mut satellites = self.satellites;
            let mut widgets = satellite.widgets;
            let mut dock = self.dock;
            let mut open = satellites.write();
            let mut leaving = widgets.write();
            let mut docked = dock.write();

            open.retain(|s| s.zone != satellite.zone);
            docked.extend(std::mem::take(&mut *leaving));
            scopes
                .remove(&satellite.zone)
                .expect("the checked satellite scope remains locked until retirement")
        };
        drop(retired_scope);
        true
    }

    /// Fork a widget into an independently ticking twin: fresh id, state
    /// seeded from the source's CURRENT values. Its scope is retained inside
    /// the world-lived model state, so the clone outlives whichever window
    /// minted it.
    pub fn clone_widget(&self, widget: &Widget) -> Widget {
        let snapshot = widget.state.peek().clone();
        // Mint from the runtime's ROOT scope, not the drop handler's zone
        // scope: dioxus records the creating scope for its dead-signal
        // diagnostics, and a zone-scoped origin makes every later ticker
        // write warn. The DndScope controls storage lifetime independently.
        let scope = DndScope::new();
        let runtime = dioxus::core::Runtime::current();
        let state = runtime.in_scope(ScopeId::ROOT, || scope.with(|| Signal::new(snapshot)));
        let mut widget_scopes = self.widget_scopes;
        widget_scopes.write().push(scope);
        Widget {
            id: self.mint_id(),
            kind: widget.kind,
            state,
        }
    }

    /// Apply a drop: `Copy` clones a live twin into the target while the
    /// source keeps the original; everything else (Move, and Link which this
    /// example treats as Move) relocates the dragged widget. A target zone
    /// that vanished mid-flight falls back to the dock - a widget can never
    /// be lost.
    pub fn deliver(&self, widget: Widget, to: ZoneId, effect: DropEffect) {
        let landing = match effect {
            DropEffect::Copy => self.clone_widget(&widget),
            _ => {
                self.detach(widget.id);
                widget
            }
        };
        let satellite = self
            .satellites
            .peek()
            .iter()
            .find(|s| s.zone == to)
            .copied();
        match satellite {
            Some(s) => {
                let mut widgets = s.widgets;
                widgets.write().push(landing);
            }
            None => {
                let mut dock = self.dock;
                dock.write().push(landing);
            }
        }
    }

    fn detach(&self, id: u32) {
        let mut dock = self.dock;
        dock.write().retain(|w| w.id != id);
        for satellite in self.satellites.peek().iter() {
            let mut widgets = satellite.widgets;
            widgets.write().retain(|w| w.id != id);
        }
    }

    /// Ticker ownership: exactly one window drives liveness at a time; a
    /// closing owner releases the claim so a survivor adopts it.
    pub fn claim_ticker(&self) -> bool {
        !self.ticker_claimed.swap(true, Ordering::AcqRel)
    }

    pub fn release_ticker(&self) {
        self.ticker_claimed.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    type ModelSlot = Rc<RefCell<Option<(Model, DndWorld<Widget>)>>>;

    fn creator_window() -> Element {
        let slot = use_context::<ModelSlot>();
        // As in `mission_control`: the model lives as long as the world.
        let world = use_dnd_world::<Widget>();
        let model = use_dnd_model(world, Model::new);
        *slot.borrow_mut() = Some((model, world));
        rsx! {}
    }

    /// Stands in for another open window keeping the world (and model) alive.
    fn open_window() -> Element {
        rsx! {}
    }

    fn closing_satellite_window() -> Element {
        let model = use_context::<Model>();
        let satellite = use_context::<Satellite>();
        use_drop(move || {
            let _ = model.close_satellite(satellite);
        });
        rsx! {}
    }

    fn park_model() -> (Model, DndWorld<Widget>, VirtualDom) {
        let slot = ModelSlot::default();
        let mut creator = VirtualDom::new(creator_window).with_root_context(slot.clone());
        creator.rebuild_in_place();
        let (model, world) = slot.borrow_mut().take().expect("creator parked the model");
        (model, world, creator)
    }

    #[test]
    fn satellite_close_returns_widgets_and_repeats_inert() {
        let (model, world, creator) = park_model();
        let _still_open = world.vdom(open_window);
        let initial_count = model.dock.peek().len();
        // Scope-creating and signal-creating calls need a current scope, not
        // just a runtime (Signal::new resolves the current scope id).
        let satellite = creator.in_scope(ScopeId::ROOT, || model.new_satellite(1));
        creator.in_scope(ScopeId::ROOT, || {
            let mut satellites = model.satellites;
            satellites.write().push(satellite);
        });
        let widget = model.dock.peek()[0];
        creator.in_scope(ScopeId::ROOT, || {
            model.deliver(widget, satellite.zone, DropEffect::Move)
        });
        assert_eq!(model.dock.peek().len(), initial_count - 1);
        assert_eq!(satellite.widgets.peek().len(), 1);

        let mut window = world
            .vdom(closing_satellite_window)
            .with_root_context(model.clone())
            .with_root_context(satellite);
        window.rebuild_in_place();
        drop(creator);
        drop(window);

        assert_eq!(model.dock.peek().len(), initial_count);
        assert!(model.satellites.peek().is_empty());
        assert!(satellite.widgets.try_read().is_err());
        assert!(!model.close_satellite(satellite));
        assert_eq!(model.dock.peek().len(), initial_count);
    }

    #[test]
    fn clone_widget_forks_independent_state() {
        let (model, _world, creator) = park_model();
        let source = model.dock.peek()[0];
        let clone = creator.in_scope(ScopeId::ROOT, || model.clone_widget(&source));

        assert_ne!(clone.id, source.id);
        assert_eq!(clone.kind, source.kind);
        assert_eq!(*clone.state.peek(), *source.state.peek());

        creator.in_scope(ScopeId::ROOT, || {
            let mut state = clone.state;
            state.write().ticks = 999;
        });
        assert_eq!(clone.state.peek().ticks, 999);
        assert_eq!(source.state.peek().ticks, 0);
    }

    #[test]
    fn copy_delivery_grows_target_and_keeps_source() {
        let (model, _world, creator) = park_model();
        let initial_count = model.dock.peek().len();
        let satellite = creator.in_scope(ScopeId::ROOT, || model.new_satellite(1));
        creator.in_scope(ScopeId::ROOT, || {
            let mut satellites = model.satellites;
            satellites.write().push(satellite);
        });
        let source = model.dock.peek()[1];
        creator.in_scope(ScopeId::ROOT, || {
            model.deliver(source, satellite.zone, DropEffect::Copy)
        });

        assert_eq!(
            model.dock.peek().len(),
            initial_count,
            "Copy must not detach the source"
        );
        assert!(model.dock.peek().iter().any(|w| w.id == source.id));
        let landed = satellite.widgets.peek()[0];
        assert_ne!(landed.id, source.id);
        assert_eq!(landed.kind, source.kind);

        // An unknown zone can never lose a widget: it lands in the dock.
        creator.in_scope(ScopeId::ROOT, || {
            model.deliver(landed, ZoneId::new(9999), DropEffect::Move)
        });
        assert!(satellite.widgets.peek().is_empty());
        assert_eq!(model.dock.peek().len(), initial_count + 1);
    }

    #[test]
    fn initial_dashboard_seeds_every_widget_kind() {
        let (model, _world, _creator) = park_model();
        let kinds = model
            .dock
            .peek()
            .iter()
            .map(|widget| widget.kind)
            .collect::<Vec<_>>();

        assert_eq!(kinds.as_slice(), &WidgetKind::ALL);
    }
}
