//! Shared live model: the widgets, who holds them, and how they move. The drag payload,
//! [`Widget`], is a handle to the same signal every window renders, not a snapshot.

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

    /// Stable `data-kind` value that `theme.rs` styles by.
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

/// State shared by every widget kind; each body reads only the fields it needs.
#[derive(Clone, PartialEq, Debug)]
pub struct WidgetState {
    /// 50ms ticks since creation (the stopwatch derives mm:ss.t).
    pub ticks: u64,
    /// Sparkline window, newest last, values in 0..1, capped at 60.
    pub samples: Vec<f64>,
    /// Deploy ring progress in 0..1; wraps.
    pub level: f64,
    /// Crew pulse in beats per minute.
    pub bpm: f64,
    /// xorshift PRNG state, so liveness needs no `rand` dependency.
    pub seed: u64,
}

impl WidgetState {
    pub fn seeded(seed: u64, level: f64) -> Self {
        // Pre-filled so the sparkline looks live on the first frame instead of
        // growing from a dot.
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

/// One open satellite window.
#[derive(Clone, Copy, PartialEq)]
pub struct Satellite {
    pub n: u32,
    pub zone: ZoneId,
    pub widgets: Signal<Vec<Widget>>,
}

/// App-wide state created by `use_dnd_world_with`, so its signals live while any window
/// is open. A satellite's scope is reclaimed on close; cloned widgets' scopes are kept.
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

    /// Returns a closing satellite's widgets to the dock and reclaims its list signal;
    /// `false` if it was already retired. Call only from the window's `use_drop`, where no
    /// signal guard is live (same contract as desktop-multiwindow's `close_tray`).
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

    /// Forks a widget into an independent twin with a fresh id and the source's current
    /// state. Its scope lives in the model, so the twin outlives the window that minted it.
    pub fn clone_widget(&self, widget: &Widget) -> Widget {
        let snapshot = widget.state.peek().clone();
        // Create under ROOT: dioxus tags a signal with its creating scope, and a
        // zone-scoped origin makes every later ticker write warn. `DndScope` alone
        // decides the lifetime.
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

    /// Applies a drop: `Copy` adds a live twin to `to`; any other effect moves the widget.
    /// An unknown `to` (a satellite closed mid-drag) lands it in the dock.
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

    /// Returns `true` if this window now drives the ticker. One window ticks at a time;
    /// the owner calls `release_ticker` on close so a survivor can claim it.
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
        let (world, model) = use_dnd_world_with::<Widget, _>(Model::new);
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
        // `Signal::new` and `DndScope` need a current scope, not just a runtime.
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

        // An unknown zone falls back to the dock.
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
