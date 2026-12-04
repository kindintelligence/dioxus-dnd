//! `SortableList` and `SortableGrid`: pointer, touch and keyboard drags
//! through real events, and rows changing mid-drag.

use std::cell::{Cell, RefCell};

use dioxus::core::ElementId;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use super::harness::*;

/// A list or grid of string items that applies its own sorts, as an app would.
#[derive(Clone, Props)]
pub(super) struct ReorderFixture {
    items: std::rc::Rc<RefCell<Vec<&'static str>>>,
    /// Whether rows get an `item_key`, or fall back to positional keys.
    keyed: bool,
    /// The item each overlay render showed; `None` means the overlay was asked
    /// for an index past the end of the list.
    overlay_shown: std::rc::Rc<RefCell<Vec<Option<&'static str>>>>,
}

impl PartialEq for ReorderFixture {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.items, &other.items)
    }
}

impl ReorderFixture {
    pub(super) fn new(items: &[&'static str]) -> Self {
        Self {
            items: std::rc::Rc::new(RefCell::new(items.to_vec())),
            keyed: true,
            overlay_shown: std::rc::Rc::default(),
        }
    }

    fn without_item_key(mut self) -> Self {
        self.keyed = false;
        self
    }

    fn items(&self) -> Vec<&'static str> {
        self.items.borrow().clone()
    }

    fn item_key(&self) -> Option<Callback<usize, String>> {
        let items = self.items();
        self.keyed
            .then(|| Callback::new(move |ix: usize| items[ix].to_string()))
    }
}

fn reorder_list_app(fx: ReorderFixture) -> Element {
    let items = fx.items();
    let (rows, ghosts) = (items.clone(), items.clone());
    let shown = fx.overlay_shown.clone();
    let model = fx.items.clone();
    rsx! {
        SortableList {
            id: "reorder-list",
            len: items.len(),
            item_key: fx.item_key(),
            render: move |ix: usize| rsx! { span { "{rows[ix]}" } },
            overlay: move |ix: usize| {
                let item = ghosts.get(ix).copied();
                shown.borrow_mut().push(item);
                rsx! { span { "{item.unwrap_or_default()}" } }
            },
            on_sort: move |ev: SortEvent| apply_sort(&mut model.borrow_mut(), ev),
        }
    }
}

fn reorder_grid_app(fx: ReorderFixture) -> Element {
    let items = fx.items();
    let tiles = items.clone();
    let model = fx.items.clone();
    rsx! {
        SortableGrid {
            id: "reorder-grid",
            len: items.len(),
            cols: 3,
            item_key: fx.item_key(),
            render: move |ix: usize| rsx! { span { "{tiles[ix]}" } },
            on_sort: move |ev: SortEvent| apply_sort(&mut model.borrow_mut(), ev),
        }
    }
}

fn reorder_swap_grid_app(fx: ReorderFixture) -> Element {
    let items = fx.items();
    let tiles = items.clone();
    let model = fx.items.clone();
    rsx! {
        SortableGrid {
            id: "reorder-grid",
            len: items.len(),
            cols: 3,
            mode: ReorderMode::Swap,
            item_key: fx.item_key(),
            render: move |ix: usize| rsx! { span { "{tiles[ix]}" } },
            on_sort: move |ev: SortEvent| apply_swap(&mut model.borrow_mut(), ev),
        }
    }
}

/// A mounted list or grid whose container and items report fixed rects.
pub(super) struct ReorderHarness {
    pub(super) dom: TestDom,
    ids: ElementIdTracker,
    container: ElementId,
    items: Vec<ElementId>,
    rects: Vec<std::rc::Rc<Cell<Rect>>>,
    focus: Vec<std::rc::Rc<Cell<bool>>>,
    /// The item each pointer pressed; pointer capture routes its later events there.
    captured: std::collections::HashMap<i32, ElementId>,
}

impl ReorderHarness {
    fn mount(
        app: fn(ReorderFixture) -> Element,
        fx: &ReorderFixture,
        container_id: &str,
        container_rect: Rect,
        item_rects: &[Rect],
    ) -> Self {
        let mut dom = TestDom::new_with_props(app, fx.clone());
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);
        let container = *ids.by_id.get(container_id).expect("container id");
        let items: Vec<ElementId> = ids
            .listeners
            .iter()
            .filter(|(name, id)| *name == "mounted" && *id != container)
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(
            items.len(),
            item_rects.len(),
            "one mounted element per item"
        );
        dispatch_mounted(
            &mut dom,
            container,
            TestMounted::tracking(
                std::rc::Rc::new(Cell::new(container_rect)),
                std::rc::Rc::default(),
            ),
        );
        let rects: Vec<_> = item_rects
            .iter()
            .map(|rect| std::rc::Rc::new(Cell::new(*rect)))
            .collect();
        let mut focus = Vec::new();
        for (item, rect) in items.iter().zip(&rects) {
            let mounted = TestMounted::tracking(rect.clone(), std::rc::Rc::default());
            focus.push(mounted.focused.clone());
            dispatch_mounted(&mut dom, *item, mounted);
        }
        flush_dom(&mut dom, &mut ids);
        Self {
            dom,
            ids,
            container,
            items,
            rects,
            focus,
            captured: std::collections::HashMap::new(),
        }
    }

    /// The items (by mount order) that were given focus.
    fn focused(&self) -> Vec<usize> {
        (0..self.focus.len())
            .filter(|&ix| self.focus[ix].get())
            .collect()
    }

    /// Three 200x40 rows stacked from y = 0.
    pub(super) fn list(fx: &ReorderFixture) -> Self {
        let rows = [0.0, 40.0, 80.0].map(|y| Rect::new(0.0, y, 200.0, 40.0));
        Self::mount(
            reorder_list_app,
            fx,
            "reorder-list",
            Rect::new(0.0, 0.0, 200.0, 120.0),
            &rows,
        )
    }

    /// Three 40x40 tiles in one row from x = 0.
    fn grid(fx: &ReorderFixture) -> Self {
        let tiles = [0.0, 40.0, 80.0].map(|x| Rect::new(x, 0.0, 40.0, 40.0));
        Self::mount(
            reorder_grid_app,
            fx,
            "reorder-grid",
            Rect::new(0.0, 0.0, 120.0, 40.0),
            &tiles,
        )
    }

    /// [`Self::grid`] in [`ReorderMode::Swap`].
    fn swap_grid(fx: &ReorderFixture) -> Self {
        let tiles = [0.0, 40.0, 80.0].map(|x| Rect::new(x, 0.0, 40.0, 40.0));
        Self::mount(
            reorder_swap_grid_app,
            fx,
            "reorder-grid",
            Rect::new(0.0, 0.0, 120.0, 40.0),
            &tiles,
        )
    }

    fn pointer(&mut self, target: ElementId, name: &str, data: TestPointer) {
        dispatch_pointer(&mut self.dom, target, name, data);
        flush_dom(&mut self.dom, &mut self.ids);
    }

    /// Press the item that was at `index` when the harness mounted.
    pub(super) fn press_item(&mut self, index: usize, data: TestPointer) {
        self.captured.insert(data.pointer_id, self.items[index]);
        self.pointer(self.items[index], "pointerdown", data);
    }

    /// Where the mouse's events go: the item it pressed, else the container.
    fn mouse_target(&self) -> ElementId {
        self.captured.get(&1).copied().unwrap_or(self.container)
    }

    pub(super) fn move_to(&mut self, x: f64, y: f64) {
        self.pointer(
            self.mouse_target(),
            "pointermove",
            mouse(x, y, MouseStep::Move),
        );
    }

    fn release_at(&mut self, x: f64, y: f64) {
        self.pointer(self.mouse_target(), "pointerup", mouse(x, y, MouseStep::Up));
    }

    /// Re-render after the test changed the fixture's items.
    fn rerender(&mut self) {
        self.dom.mark_dirty(ScopeId::APP);
        flush_dom(&mut self.dom, &mut self.ids);
    }

    /// Move `pointer_id` (a finger) to `(x, y)`, routed to the item it pressed.
    fn move_finger(&mut self, pointer_id: i32, x: f64, y: f64) {
        let target = self.captured[&pointer_id];
        let mut data = finger(pointer_id, x, y);
        data.held = dioxus::html::input_data::MouseButtonSet::from(
            dioxus::html::input_data::MouseButton::Primary,
        );
        self.pointer(target, "pointermove", data);
    }

    /// Let every pending touch hold timer run out (the 250ms long-press).
    fn hold_elapses(&mut self) {
        let timers: Vec<ElementId> = self
            .ids
            .listeners
            .iter()
            .filter(|(name, _)| *name == "animationend")
            .map(|(_, id)| *id)
            .collect();
        for timer in timers {
            dispatch_animationend(&mut self.dom, timer, 0.25);
        }
        flush_dom(&mut self.dom, &mut self.ids);
    }

    /// Focus the item that was at `index` when the harness mounted.
    fn focus_item(&mut self, index: usize) {
        dispatch_focus(&mut self.dom, self.items[index]);
        flush_dom(&mut self.dom, &mut self.ids);
    }

    /// Press `key` on the item that was at `index` when the harness mounted.
    fn key_on(&mut self, index: usize, key: Key) {
        dispatch_key(&mut self.dom, self.items[index], key);
        flush_dom(&mut self.dom, &mut self.ids);
    }

    /// What the list's live region last announced.
    fn announcement(&self) -> String {
        let html = dioxus_ssr::render(self.dom.vdom());
        let start = html.find(r#"role="status""#).expect("a live region");
        let text_start = start + html[start..].find('>').expect("tag closes") + 1;
        html[text_start..text_start + html[text_start..].find('<').expect("closes")].to_string()
    }
}

#[derive(Clone, Copy)]
pub(super) enum MouseStep {
    Down,
    Move,
    Up,
}

/// The primary mouse button (pointer 1) pressing, moving held, or releasing.
pub(super) fn mouse(x: f64, y: f64, step: MouseStep) -> TestPointer {
    use dioxus::html::input_data::{MouseButton, MouseButtonSet};
    let (held, trigger) = match step {
        MouseStep::Down => (
            MouseButtonSet::from(MouseButton::Primary),
            Some(MouseButton::Primary),
        ),
        MouseStep::Move => (MouseButtonSet::from(MouseButton::Primary), None),
        MouseStep::Up => (MouseButtonSet::empty(), Some(MouseButton::Primary)),
    };
    TestPointer {
        pointer_id: 1,
        client: Point::new(x, y),
        pointer_type: "mouse",
        is_primary: true,
        modifiers: Modifiers::empty(),
        held,
        trigger,
    }
}

/// A finger touching down; touch pointers are primary within their own type.
pub(super) fn finger(pointer_id: i32, x: f64, y: f64) -> TestPointer {
    TestPointer {
        pointer_id,
        client: Point::new(x, y),
        pointer_type: "touch",
        is_primary: true,
        modifiers: Modifiers::empty(),
        held: dioxus::html::input_data::MouseButtonSet::empty(),
        trigger: None,
    }
}

#[test]
fn sortable_list_keeps_a_mouse_drag_when_a_finger_touches_another_row() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    // A palm lands on row "b" mid-drag and holds past the long-press delay.
    list.press_item(1, finger(7, 50.0, 60.0));
    list.hold_elapses();
    list.move_to(50.0, 112.0);
    list.release_at(50.0, 112.0);
    assert_eq!(
        fx.items(),
        ["b", "c", "a"],
        "the mouse drag must still drop \"a\" below \"c\""
    );
}

#[test]
fn sortable_list_drag_follows_its_item_when_a_row_above_is_removed() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(2, mouse(50.0, 100.0, MouseStep::Down));
    list.move_to(50.0, 50.0);
    // "a" is removed mid-drag, in the same frame as a pointer move.
    fx.overlay_shown.borrow_mut().clear();
    fx.items.borrow_mut().remove(0);
    list.dom.mark_dirty(ScopeId::APP);
    list.move_to(50.0, 52.0);
    list.move_to(50.0, 54.0);
    let shown = fx.overlay_shown.borrow().clone();
    assert!(!shown.is_empty(), "the overlay keeps rendering mid-drag");
    assert!(
        shown.iter().all(|item| *item == Some("c")),
        "the overlay must keep showing the dragged item, got {shown:?}"
    );
    list.release_at(50.0, 54.0);
    assert_eq!(
        fx.items(),
        ["c", "b"],
        "dropping on \"b\" moves \"c\" above it"
    );
}

#[test]
fn sortable_list_with_item_key_rebaselines_slots_when_a_row_above_is_removed() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    // Pick up "c" (80..120) and drag over "b" (40..80), displacing "b".
    list.press_item(2, mouse(50.0, 100.0, MouseStep::Down));
    list.move_to(50.0, 50.0);
    // Remove "a" mid-drag so "b" shifts to 0..40 and "c" shifts to 40..80.
    fx.items.borrow_mut().remove(0);
    list.rects[1].set(Rect::new(0.0, 0.0, 200.0, 40.0));
    list.rects[2].set(Rect::new(0.0, 40.0, 200.0, 40.0));
    list.rerender();
    // Drop "c" on "b"'s new position (above its new midpoint 20, outside stale 40..120).
    list.release_at(50.0, 15.0);
    assert_eq!(
        fx.items(),
        ["c", "b"],
        "dropping \"c\" on shifted \"b\" must commit after re-baselining slots"
    );
}

#[test]
fn sortable_list_overlay_never_shows_another_item_when_a_row_is_inserted_above() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(2, mouse(50.0, 100.0, MouseStep::Down));
    list.move_to(50.0, 50.0);
    // "x" is inserted at the front mid-drag, in the same frame as a pointer move.
    fx.overlay_shown.borrow_mut().clear();
    fx.items.borrow_mut().insert(0, "x");
    list.dom.mark_dirty(ScopeId::APP);
    list.move_to(50.0, 52.0);
    list.move_to(50.0, 54.0);
    let shown = fx.overlay_shown.borrow().clone();
    assert!(!shown.is_empty(), "the overlay keeps rendering mid-drag");
    assert!(
        shown.iter().all(|item| *item == Some("c")),
        "the overlay must keep showing the dragged item, got {shown:?}"
    );
    list.release_at(50.0, 54.0);
    assert_eq!(
        fx.items(),
        ["x", "a", "c", "b"],
        "dropping on \"b\" moves \"c\" above it"
    );
}

#[test]
fn sortable_list_removing_the_dragged_row_ends_the_drag() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(1, mouse(50.0, 60.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    // "b" is removed mid-drag; its pointer capture (and release) goes with it.
    fx.items.borrow_mut().retain(|item| *item != "b");
    list.rects[2].set(Rect::new(0.0, 40.0, 200.0, 40.0));
    list.rerender();
    assert_eq!(fx.items(), ["a", "c"], "no other row moves in its place");

    // The next press starts a fresh drag, not a second pointer.
    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 70.0);
    list.release_at(50.0, 70.0);
    assert_eq!(fx.items(), ["c", "a"]);
}

#[test]
fn sortable_list_removing_a_pressed_row_releases_the_press() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(1, mouse(50.0, 60.0, MouseStep::Down));
    // "b" is removed before the drag threshold; its release is lost with it.
    fx.items.borrow_mut().retain(|item| *item != "b");
    list.rects[2].set(Rect::new(0.0, 40.0, 200.0, 40.0));
    list.rerender();

    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 70.0);
    list.release_at(50.0, 70.0);
    assert_eq!(fx.items(), ["c", "a"], "the next press must start a drag");
}

#[test]
fn sortable_list_without_item_key_ends_a_drag_when_rows_are_added_or_removed() {
    let fx = ReorderFixture::new(&["a", "b", "c"]).without_item_key();
    let mut list = ReorderHarness::list(&fx);
    list.press_item(1, mouse(50.0, 60.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    // Without keys, removing "a" puts "c" at the dragged index.
    fx.items.borrow_mut().remove(0);
    list.rerender();
    assert!(
        !dioxus_ssr::render(list.dom.vdom()).contains(r#"data-active="true""#),
        "the drag ends when rows change without keys"
    );
    list.move_to(50.0, 10.0);
    list.release_at(50.0, 10.0);
    assert_eq!(fx.items(), ["b", "c"], "no item may move");
}

#[test]
fn sortable_grid_keeps_a_mouse_drag_when_a_finger_touches_another_tile() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut grid = ReorderHarness::grid(&fx);
    grid.press_item(0, mouse(20.0, 20.0, MouseStep::Down));
    grid.move_to(100.0, 20.0);
    // The finger lands on tile "b" and drags across it (tiles drag on contact).
    grid.press_item(1, finger(7, 60.0, 20.0));
    grid.move_finger(7, 60.0, 35.0);
    grid.move_to(101.0, 20.0);
    grid.release_at(101.0, 20.0);
    assert_eq!(
        fx.items(),
        ["b", "c", "a"],
        "the mouse drag must still drop \"a\" on \"c\"'s tile"
    );
}

#[test]
fn sortable_grid_drag_follows_its_tile_when_a_tile_is_inserted_before_it() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut grid = ReorderHarness::grid(&fx);
    grid.press_item(2, mouse(100.0, 20.0, MouseStep::Down));
    grid.move_to(20.0, 20.0);
    // "x" is added at the front elsewhere while "c" is in the user's hand.
    grid.ids.text_attributes.clear();
    fx.items.borrow_mut().insert(0, "x");
    grid.rerender();
    let picked_up = grid.items[2];
    let marked: Vec<ElementId> = grid
        .ids
        .text_attributes
        .iter()
        .filter(|(name, value, _)| *name == "data-dragging" && value == "true")
        .map(|(_, _, element)| *element)
        .collect();
    assert!(
        marked.iter().all(|element| *element == picked_up),
        "only \"c\"'s tile ({picked_up:?}) may be marked as dragging, got {marked:?}"
    );
    grid.release_at(20.0, 20.0);
    assert_eq!(
        fx.items(),
        ["x", "c", "a", "b"],
        "dropping on \"a\" must move \"c\", the tile that was picked up"
    );
}

#[test]
fn sortable_grid_removing_the_dragged_tile_ends_the_drag() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut grid = ReorderHarness::grid(&fx);
    grid.press_item(1, mouse(60.0, 20.0, MouseStep::Down));
    grid.move_to(100.0, 20.0);
    // "b" is removed mid-drag; its release may never reach the grid.
    fx.items.borrow_mut().retain(|item| *item != "b");
    grid.rects[2].set(Rect::new(40.0, 0.0, 40.0, 40.0));
    grid.rerender();
    assert_eq!(fx.items(), ["a", "c"], "no other tile moves in its place");

    grid.press_item(0, mouse(20.0, 20.0, MouseStep::Down));
    grid.move_to(60.0, 20.0);
    grid.release_at(60.0, 20.0);
    assert_eq!(fx.items(), ["c", "a"], "the next press must start a drag");
}

#[test]
fn sortable_list_reorders_from_the_keyboard_and_announces_each_step() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.focus_item(0);
    list.key_on(0, Key::Character(" ".into()));
    assert!(
        list.announcement().starts_with("Picked up item 1."),
        "pickup is announced: {:?}",
        list.announcement()
    );
    list.key_on(0, Key::ArrowDown);
    assert_eq!(list.announcement(), "Over item 2.");
    list.key_on(0, Key::ArrowDown);
    assert_eq!(list.announcement(), "Over item 3.");
    list.key_on(0, Key::Enter);
    assert_eq!(
        fx.items(),
        ["b", "c", "a"],
        "dropping on the last row moves \"a\" below it"
    );
    assert_eq!(list.announcement(), "Dropped in item 3.");
}

#[test]
fn sortable_grid_reorders_from_the_keyboard_in_insert_and_swap_modes() {
    let insert_fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut insert_grid = ReorderHarness::grid(&insert_fx);
    insert_grid.focus_item(0);
    insert_grid.key_on(0, Key::Character(" ".into()));
    assert!(
        insert_grid.announcement().starts_with("Picked up item 1."),
        "insert pickup: {:?}",
        insert_grid.announcement()
    );
    insert_grid.key_on(0, Key::ArrowRight);
    assert_eq!(insert_grid.announcement(), "Over item 2.");
    insert_grid.key_on(0, Key::ArrowRight);
    assert_eq!(insert_grid.announcement(), "Over item 3.");
    insert_grid.key_on(0, Key::Enter);
    assert_eq!(insert_fx.items(), ["b", "c", "a"]);
    assert_eq!(insert_grid.announcement(), "Dropped in item 3.");

    let swap_fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut swap_grid = ReorderHarness::swap_grid(&swap_fx);
    swap_grid.focus_item(0);
    swap_grid.key_on(0, Key::Character(" ".into()));
    assert!(
        swap_grid.announcement().starts_with("Picked up item 1."),
        "swap pickup: {:?}",
        swap_grid.announcement()
    );
    swap_grid.key_on(0, Key::ArrowRight);
    assert_eq!(swap_grid.announcement(), "Over item 2.");
    swap_grid.key_on(0, Key::ArrowRight);
    assert_eq!(swap_grid.announcement(), "Over item 3.");
    swap_grid.key_on(0, Key::Enter);
    assert_eq!(swap_fx.items(), ["c", "b", "a"]);
    assert_eq!(swap_grid.announcement(), "Dropped in item 3.");
}

#[test]
fn sortable_list_keyboard_drop_focuses_the_moved_row() {
    // A keyed row moves its element; a positional row stays and shows "a".
    for (fx, element) in [
        (ReorderFixture::new(&["a", "b", "c"]), 0),
        (ReorderFixture::new(&["a", "b", "c"]).without_item_key(), 2),
    ] {
        let mut list = ReorderHarness::list(&fx);
        list.focus_item(0);
        list.key_on(0, Key::Character(" ".into()));
        list.key_on(0, Key::ArrowDown);
        list.key_on(0, Key::ArrowDown);
        list.key_on(0, Key::Enter);
        list.rerender();
        assert_eq!(fx.items(), ["b", "c", "a"]);
        assert_eq!(list.focused(), [element], "keyed: {}", fx.keyed);
    }
}

#[test]
fn sortable_list_without_item_key_settles_the_overlay_as_the_dropped_row() {
    let fx = ReorderFixture::new(&["a", "b", "c"]).without_item_key();
    let mut list = ReorderHarness::list(&fx);
    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    list.release_at(50.0, 110.0);
    assert_eq!(fx.items(), ["b", "c", "a"]);
    fx.overlay_shown.borrow_mut().clear();
    list.rerender();
    let shown = fx.overlay_shown.borrow().clone();
    assert!(!shown.is_empty(), "the overlay settles after the drop");
    assert!(shown.iter().all(|item| *item == Some("a")), "{shown:?}");
}

#[test]
fn sortable_list_keyboard_escape_puts_the_row_back() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.focus_item(2);
    list.key_on(2, Key::Enter);
    list.key_on(2, Key::ArrowDown);
    list.key_on(2, Key::Escape);
    assert_eq!(list.announcement(), "Drag cancelled.");
    list.key_on(2, Key::Enter);
    assert!(
        list.announcement().starts_with("Picked up"),
        "Enter after a cancel picks up again rather than dropping"
    );
    assert_eq!(fx.items(), ["a", "b", "c"], "no row moved");
}

#[test]
fn sortable_list_a_flick_released_before_the_next_frame_lands_where_released() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    list.release_at(50.0, 110.0);
    assert_eq!(fx.items(), ["b", "c", "a"]);
    list.rerender();
    // The keyed rows moved with their items.
    list.rects[0].set(Rect::new(0.0, 80.0, 200.0, 40.0));
    list.rects[1].set(Rect::new(0.0, 0.0, 200.0, 40.0));
    list.rects[2].set(Rect::new(0.0, 40.0, 200.0, 40.0));

    // Flick "b" past the middle of "c" and let go, with no render between.
    list.press_item(1, mouse(50.0, 20.0, MouseStep::Down));
    let b = list.items[1];
    dispatch_pointer(
        &mut list.dom,
        b,
        "pointermove",
        mouse(50.0, 65.0, MouseStep::Move),
    );
    dispatch_pointer(
        &mut list.dom,
        b,
        "pointerup",
        mouse(50.0, 65.0, MouseStep::Up),
    );
    flush_dom(&mut list.dom, &mut list.ids);
    assert_eq!(fx.items(), ["c", "b", "a"], "\"b\" lands below \"c\"");
}

#[test]
fn sortable_list_release_outside_the_rows_commits_nothing() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut list = ReorderHarness::list(&fx);
    list.press_item(0, mouse(50.0, 20.0, MouseStep::Down));
    list.move_to(50.0, 110.0);
    assert!(
        dioxus_ssr::render(list.dom.vdom()).contains(r#"data-drop-target="true""#),
        "precondition: the drag targets the last row"
    );
    list.move_to(500.0, 500.0);
    list.release_at(500.0, 500.0);
    assert_eq!(fx.items(), ["a", "b", "c"], "no row moves");
    assert!(
        !dioxus_ssr::render(list.dom.vdom()).contains("data-dragging"),
        "the drag is over"
    );
}

#[test]
fn sortable_grid_in_swap_mode_exchanges_the_two_tiles() {
    let fx = ReorderFixture::new(&["a", "b", "c"]);
    let mut grid = ReorderHarness::swap_grid(&fx);
    assert!(dioxus_ssr::render(grid.dom.vdom()).contains(r#"data-mode="swap""#));
    grid.press_item(0, mouse(20.0, 20.0, MouseStep::Down));
    grid.move_to(100.0, 20.0);
    let previewing = dioxus_ssr::render(grid.dom.vdom());
    assert_eq!(
        inline_translation(tag_enclosing(&previewing, "<span>c</span>")),
        Some(Point::new(-80.0, 0.0)),
        "the hovered tile previews in the dragged tile's slot: {previewing}"
    );
    assert_eq!(
        inline_translation(tag_enclosing(&previewing, "<span>b</span>")),
        None,
        "the tile in between does not shift: {previewing}"
    );
    grid.release_at(100.0, 20.0);
    assert_eq!(
        fx.items(),
        ["c", "b", "a"],
        "\"a\" and \"c\" trade places; \"b\" stays put"
    );
}

/// The opening tag of the sortable item whose content starts with `text`.
pub(super) fn tag_enclosing<'a>(html: &'a str, text: &str) -> &'a str {
    let at = html
        .find(&format!(">{text}<"))
        .unwrap_or_else(|| panic!("{text:?} rendered: {html}"));
    let mut cursor = at;
    loop {
        let start = html[..cursor].rfind('<').expect("an opening tag");
        let tag = &html[start..=at];
        if tag.contains("data-sortable-item") {
            return tag;
        }
        cursor = start;
    }
}

#[test]
fn sortable_list_drag_after_an_idle_keyed_reorder_uses_the_rows_new_places() {
    let order = std::rc::Rc::new(RefCell::new(vec!["a", "b"]));
    let sorts = std::rc::Rc::new(RefCell::new(Vec::<SortEvent>::new()));

    #[derive(Clone, Props)]
    struct ListProps {
        order: std::rc::Rc<RefCell<Vec<&'static str>>>,
        sorts: std::rc::Rc<RefCell<Vec<SortEvent>>>,
    }
    impl PartialEq for ListProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.order, &other.order)
        }
    }

    fn app(props: ListProps) -> Element {
        let items = props.order.borrow().clone();
        let keys_items = items.clone();
        let sorts = props.sorts.clone();
        rsx! {
            SortableList {
                id: "sort-list",
                len: items.len(),
                item_key: move |ix: usize| keys_items[ix].to_string(),
                render: move |ix: usize| {
                    let key = items[ix];
                    rsx! { span { id: "child-{key}", "{key}" } }
                },
                on_sort: move |ev| sorts.borrow_mut().push(ev),
            }
        }
    }

    let mut dom = TestDom::new_with_props(
        app,
        ListProps {
            order: order.clone(),
            sorts: sorts.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("sort-list").expect("sort-list id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), 2, "2 rows register onmounted");
    let row_b_id = row_ids[1];

    let rect_a = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 40.0)));
    let rect_b = std::rc::Rc::new(Cell::new(Rect::new(0.0, 40.0, 200.0, 40.0)));
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::tracking(
            std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 80.0))),
            std::rc::Rc::default(),
        ),
    );
    dispatch_mounted(
        &mut dom,
        row_ids[0],
        TestMounted::tracking(rect_a.clone(), std::rc::Rc::default()),
    );
    dispatch_mounted(
        &mut dom,
        row_b_id,
        TestMounted::tracking(rect_b.clone(), std::rc::Rc::default()),
    );
    flush_dom(&mut dom, &mut ids);

    // The app puts "b" first while idle; the keyed DOM nodes move with it.
    *order.borrow_mut() = vec!["b", "a"];
    rect_b.set(Rect::new(0.0, 0.0, 200.0, 40.0));
    rect_a.set(Rect::new(0.0, 40.0, 200.0, 40.0));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);

    // Drag "b" from the top row past the middle of "a" below it.
    dispatch_pointer(
        &mut dom,
        row_b_id,
        "pointerdown",
        mouse(50.0, 20.0, MouseStep::Down),
    );
    flush_dom(&mut dom, &mut ids);
    dispatch_pointer(
        &mut dom,
        row_b_id,
        "pointermove",
        mouse(50.0, 65.0, MouseStep::Move),
    );
    flush_dom(&mut dom, &mut ids);
    dispatch_pointer(
        &mut dom,
        row_b_id,
        "pointerup",
        mouse(50.0, 65.0, MouseStep::Up),
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(
        sorts.borrow().as_slice(),
        &[SortEvent::new(0, 1)],
        "\"b\" (now first) moves below \"a\""
    );
}

/// Even across the tile's midline: no DOM writes and no `render` calls.
#[test]
fn sortable_grid_pointer_moves_within_a_tile_change_nothing() {
    #[derive(Clone, Props)]
    struct GridProps {
        render_calls: std::rc::Rc<Cell<usize>>,
    }
    impl PartialEq for GridProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.render_calls, &other.render_calls)
        }
    }

    fn app(props: GridProps) -> Element {
        let render_calls = props.render_calls.clone();
        rsx! {
            SortableGrid {
                id: "quiet-grid",
                len: 4,
                cols: 2,
                render: move |ix: usize| {
                    render_calls.set(render_calls.get() + 1);
                    rsx! { "tile-{ix}" }
                },
                on_sort: move |_| {},
            }
        }
    }

    let render_calls = std::rc::Rc::new(Cell::new(0));
    let mut dom = TestDom::new_with_props(
        app,
        GridProps {
            render_calls: render_calls.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let grid = *ids.by_id.get("quiet-grid").expect("grid id");
    let tiles: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != grid)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(tiles.len(), 4);
    dispatch_mounted(
        &mut dom,
        grid,
        TestMounted::tracking(
            std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 200.0))),
            std::rc::Rc::default(),
        ),
    );
    for (ix, tile) in tiles.iter().enumerate() {
        let (col, row) = ((ix % 2) as f64, (ix / 2) as f64);
        dispatch_mounted(
            &mut dom,
            *tile,
            TestMounted::tracking(
                std::rc::Rc::new(Cell::new(Rect::new(col * 100.0, row * 100.0, 100.0, 100.0))),
                std::rc::Rc::default(),
            ),
        );
    }
    flush_dom(&mut dom, &mut ids);

    dispatch_pointer(
        &mut dom,
        tiles[0],
        "pointerdown",
        mouse(50.0, 50.0, MouseStep::Down),
    );
    // The first move picks the tile up; the second settles hover on the far tile.
    for _ in 0..2 {
        dispatch_pointer(
            &mut dom,
            tiles[0],
            "pointermove",
            mouse(150.0, 150.0, MouseStep::Move),
        );
    }
    flush_dom(&mut dom, &mut ids);
    assert!(
        dioxus_ssr::render(dom.vdom()).contains(r#"data-drop-target="true""#),
        "precondition: the drag targets the far tile"
    );

    render_calls.set(0);
    ids.text_attributes.clear();
    for step in 0..20 {
        let wiggle = f64::from(step % 10) * 2.0;
        dispatch_pointer(
            &mut dom,
            tiles[0],
            "pointermove",
            mouse(140.0 + wiggle, 140.0 + wiggle, MouseStep::Move),
        );
        dom.render_immediate(&mut ids);
    }
    assert_eq!(
        render_calls.get(),
        0,
        "20 moves within the target tile must not re-render tiles"
    );
    assert!(
        ids.text_attributes.is_empty(),
        "20 moves within the target tile must not touch the DOM: {:?}",
        ids.text_attributes
    );
}

#[test]
fn sortable_list_a_grip_pressed_mid_drag_does_not_arm_its_row() {
    #[derive(Clone, Props)]
    struct GripProps {
        items: std::rc::Rc<RefCell<Vec<&'static str>>>,
    }
    impl PartialEq for GripProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.items, &other.items)
        }
    }

    fn app(props: GripProps) -> Element {
        let items = props.items.borrow().clone();
        let (keys, rows) = (items.clone(), items.clone());
        let model = props.items.clone();
        rsx! {
            SortableList {
                id: "grip-list",
                len: items.len(),
                handle: DragHandleMode::grip(),
                item_key: move |ix: usize| keys[ix].to_string(),
                render: move |ix: usize| rsx! { span { "{rows[ix]}" } },
                on_sort: move |ev: SortEvent| apply_sort(&mut model.borrow_mut(), ev),
            }
        }
    }

    let items = std::rc::Rc::new(RefCell::new(vec!["a", "b", "c"]));
    let mut dom = TestDom::new_with_props(
        app,
        GripProps {
            items: items.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    // Rows listen for moves; grips only for presses.
    let listens = |name: &str, id: ElementId| ids.listeners.contains(&(name, id));
    let pressable: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, _)| *name == "pointerdown")
        .map(|(_, id)| *id)
        .collect();
    let rows: Vec<ElementId> = pressable
        .iter()
        .copied()
        .filter(|id| listens("pointermove", *id))
        .collect();
    let grips: Vec<ElementId> = pressable
        .iter()
        .copied()
        .filter(|id| !listens("pointermove", *id))
        .collect();
    assert_eq!((rows.len(), grips.len()), (3, 3));
    for (ix, row) in rows.iter().enumerate() {
        dispatch_mounted(
            &mut dom,
            *row,
            TestMounted::tracking(
                std::rc::Rc::new(Cell::new(Rect::new(0.0, ix as f64 * 40.0, 200.0, 40.0))),
                std::rc::Rc::default(),
            ),
        );
    }
    flush_dom(&mut dom, &mut ids);

    // Pick "a" up from the keyboard through its grip.
    dispatch_key(&mut dom, grips[0], Key::Character(" ".into()));
    flush_dom(&mut dom, &mut ids);
    // Mid-drag, the mouse presses "b"'s grip; then the keyboard drag ends.
    dispatch_pointer(
        &mut dom,
        grips[1],
        "pointerdown",
        mouse(10.0, 60.0, MouseStep::Down),
    );
    dispatch_pointer(
        &mut dom,
        grips[1],
        "pointerup",
        mouse(10.0, 60.0, MouseStep::Up),
    );
    dispatch_key(&mut dom, grips[0], Key::Escape);
    flush_dom(&mut dom, &mut ids);

    // Now the mouse presses "b"'s body, not its grip, and drags it down.
    dispatch_pointer(
        &mut dom,
        rows[1],
        "pointerdown",
        mouse(100.0, 60.0, MouseStep::Down),
    );
    dispatch_pointer(
        &mut dom,
        rows[1],
        "pointermove",
        mouse(100.0, 110.0, MouseStep::Move),
    );
    flush_dom(&mut dom, &mut ids);
    dispatch_pointer(
        &mut dom,
        rows[1],
        "pointerup",
        mouse(100.0, 110.0, MouseStep::Up),
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(
        *items.borrow(),
        ["a", "b", "c"],
        "a grip list only drags from its grips"
    );
}

#[test]
fn sortable_grid_live_preview_and_swap_mode_render_transforms() {
    #[derive(Clone, Props)]
    struct GridPreviewProps {
        live_preview: bool,
    }
    impl PartialEq for GridPreviewProps {
        fn eq(&self, other: &Self) -> bool {
            self.live_preview == other.live_preview
        }
    }

    fn app(props: GridPreviewProps) -> Element {
        rsx! {
            SortableGrid {
                id: "grid-root",
                len: 4,
                cols: 2,
                mode: ReorderMode::Swap,
                live_preview: props.live_preview,
                render: move |ix: usize| rsx! { span { "tile-{ix}" } },
                on_sort: move |_| {},
            }
        }
    }

    let drive_swap_drag = |live_preview: bool| -> String {
        let mut dom = TestDom::new_with_props(app, GridPreviewProps { live_preview });
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);

        let grid_id = *ids.by_id.get("grid-root").expect("grid-root id");
        let tile_ids: Vec<ElementId> = ids
            .listeners
            .iter()
            .filter(|(name, id)| *name == "mounted" && *id != grid_id)
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(tile_ids.len(), 4, "4 grid tiles register onmounted");

        let rects = [
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rect::new(100.0, 0.0, 100.0, 100.0),
            Rect::new(0.0, 100.0, 100.0, 100.0),
            Rect::new(100.0, 100.0, 100.0, 100.0),
        ];
        for (tile_id, rect) in tile_ids.iter().copied().zip(rects) {
            dispatch_mounted(
                &mut dom,
                tile_id,
                TestMounted::tracking(
                    std::rc::Rc::new(Cell::new(rect)),
                    std::rc::Rc::new(Cell::new(0)),
                ),
            );
        }
        flush_dom(&mut dom, &mut ids);

        dispatch_pointer(
            &mut dom,
            tile_ids[0],
            "pointerdown",
            TestPointer {
                pointer_id: 1,
                client: Point::new(50.0, 50.0),
                pointer_type: "mouse",
                is_primary: true,
                held: dioxus::html::input_data::MouseButtonSet::from(
                    dioxus::html::input_data::MouseButton::Primary,
                ),
                trigger: Some(dioxus::html::input_data::MouseButton::Primary),
                modifiers: Modifiers::empty(),
            },
        );
        flush_dom(&mut dom, &mut ids);

        // Pointer capture routes the move to the pressed tile.
        dispatch_pointer(
            &mut dom,
            tile_ids[0],
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: Point::new(150.0, 150.0),
                pointer_type: "mouse",
                is_primary: true,
                held: dioxus::html::input_data::MouseButtonSet::from(
                    dioxus::html::input_data::MouseButton::Primary,
                ),
                trigger: None,
                modifiers: Modifiers::empty(),
            },
        );
        flush_dom(&mut dom, &mut ids);
        dioxus_ssr::render(dom.vdom())
    };

    let preview_html = drive_swap_drag(true);
    assert!(preview_html.contains(r#"data-mode="swap""#));
    let tile = |html: &str, ix: usize| tag_enclosing(html, &format!("tile-{ix}")).to_string();
    let dragged = tile(&preview_html, 0);
    assert!(dragged.contains(r#"data-dragging="true""#), "{dragged}");
    assert_eq!(
        inline_translation(&dragged),
        Some(Point::new(100.0, 100.0)),
        "the dragged tile glides into the hovered tile's slot: {dragged}"
    );
    assert_eq!(
        style_value(&dragged, "z-index"),
        Some("10"),
        "and rides above it"
    );
    assert!(
        style_value(&dragged, "transition").is_some_and(|t| t.starts_with("transform 200ms")),
        "with the slide transition: {dragged}"
    );
    let hovered = tile(&preview_html, 3);
    assert!(hovered.contains(r#"data-drop-target="true""#), "{hovered}");
    assert_eq!(
        inline_translation(&hovered),
        Some(Point::new(-100.0, -100.0)),
        "the hovered tile glides into the dragged tile's slot: {hovered}"
    );
    for ix in [1, 2] {
        let between = tile(&preview_html, ix);
        assert_eq!(
            inline_translation(&between),
            None,
            "swap mode leaves the tiles in between untranslated: {between}"
        );
    }

    let static_html = drive_swap_drag(false);
    assert!(tile(&static_html, 0).contains(r#"data-dragging="true""#));
    assert!(tile(&static_html, 3).contains(r#"data-drop-target="true""#));
    assert!(
        (0..4).all(|ix| inline_translation(&tile(&static_html, ix)).is_none())
            && !static_html.contains("transition: transform"),
        "live_preview: false must omit preview transforms and transitions: {static_html}"
    );
}

#[test]
fn sortable_list_in_rail_pointer_drag_translates_variable_width_items_and_sorts() {
    let sorts = std::rc::Rc::new(RefCell::new(Vec::<SortEvent>::new()));

    #[derive(Clone, Props)]
    struct RailProps {
        sorts: std::rc::Rc<RefCell<Vec<SortEvent>>>,
    }
    impl PartialEq for RailProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.sorts, &other.sorts)
        }
    }

    fn app(props: RailProps) -> Element {
        let sorts = props.sorts.clone();
        rsx! {
            SortableList {
                id: "rail-list",
                axis: Axis::Horizontal,
                len: 3,
                render: move |ix: usize| rsx! { span { "pill-{ix}" } },
                on_sort: move |ev| sorts.borrow_mut().push(ev),
            }
        }
    }

    let mut dom = TestDom::new_with_props(
        app,
        RailProps {
            sorts: sorts.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("rail-list").expect("rail-list id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), 3);

    let rects = [
        Rect::new(0.0, 0.0, 60.0, 40.0),
        Rect::new(70.0, 0.0, 120.0, 40.0),
        Rect::new(200.0, 0.0, 80.0, 40.0),
    ];
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::tracking(
            std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 280.0, 40.0))),
            std::rc::Rc::new(Cell::new(0)),
        ),
    );
    for (row_id, rect) in row_ids.iter().copied().zip(rects) {
        dispatch_mounted(
            &mut dom,
            row_id,
            TestMounted::tracking(
                std::rc::Rc::new(Cell::new(rect)),
                std::rc::Rc::new(Cell::new(0)),
            ),
        );
    }
    flush_dom(&mut dom, &mut ids);

    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );
    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(30.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            modifiers: Modifiers::empty(),
        },
    );
    flush_dom(&mut dom, &mut ids);

    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(150.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
            modifiers: Modifiers::empty(),
        },
    );
    flush_dom(&mut dom, &mut ids);
    let mid_html = dioxus_ssr::render(dom.vdom());
    let pill = |html: &str, ix: usize| tag_enclosing(html, &format!("pill-{ix}")).to_string();
    let dragged = pill(&mid_html, 0);
    assert!(dragged.contains(r#"data-dragging="true""#), "{dragged}");
    assert!(mid_html.contains(r#"data-drop-target="true""#));
    assert_eq!(
        (
            style_value(&dragged, "position"),
            style_value(&dragged, "z-index"),
            style_value(&dragged, "transition"),
        ),
        (Some("relative"), Some("10"), Some("none")),
        "the in-rail dragged item rides above its neighbours, tracking without a transition: {dragged}"
    );
    assert_eq!(
        inline_translation(&dragged),
        Some(Point::new(120.0, 0.0)),
        "and follows the pointer along the rail: {dragged}"
    );
    let neighbour = pill(&mid_html, 1);
    assert_eq!(
        inline_translation(&neighbour),
        Some(Point::new(-70.0, 0.0)),
        "the displaced neighbour shifts by the dragged item's pitch: {neighbour}"
    );
    assert!(
        style_value(&neighbour, "transition").is_some_and(|t| t.starts_with("transform 200ms")),
        "with the slide transition: {neighbour}"
    );

    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(260.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
            modifiers: Modifiers::empty(),
        },
    );
    flush_dom(&mut dom, &mut ids);
    let clamped_html = dioxus_ssr::render(dom.vdom());
    assert_eq!(
        inline_translation(&pill(&clamped_html, 0)),
        Some(Point::new(220.0, 0.0)),
        "the in-rail dragged item stops at the end of the rail: {clamped_html}"
    );
    for ix in [1, 2] {
        assert_eq!(
            inline_translation(&pill(&clamped_html, ix)),
            Some(Point::new(-70.0, 0.0)),
            "both trailing neighbours shift by the dragged item's pitch: {clamped_html}"
        );
    }

    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerup",
        TestPointer {
            pointer_id: 1,
            client: Point::new(260.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::empty(),
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            modifiers: Modifiers::empty(),
        },
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(sorts.borrow().as_slice(), &[SortEvent::new(0, 2)]);
    assert!(!dioxus_ssr::render(dom.vdom()).contains("data-dragging"));
}
