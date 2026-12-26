//! Semantic tags (`as_tag`, `item_tag`) and the headless attribute hooks
//! emit valid HTML and keep native roles.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, simulate_sort, DragSimProbe, SortSimProbe};

use super::harness::*;

#[tokio::test(start_paused = true)]
async fn hold_timer_inside_tr_draggable_and_sortable_item_emits_no_div_or_bare_style() {
    fn draggable_table_app() -> Element {
        rsx! {
            DndProvider::<u32> {
                table {
                    tbody {
                        Draggable::<u32> {
                            payload: 1u32,
                            as_tag: ElementTag::Tr,
                            activation: ActivationPolicy::delay(Duration::from_millis(200), 8.0),
                            "data-test-id": "drag-tr",
                            td { "drag-row-cell" }
                        }
                    }
                }
            }
        }
    }

    let mut drag_dom = TestDom::new(draggable_table_app);
    let mut drag_ids = ElementIdTracker::default();
    drag_dom.rebuild(&mut drag_ids);
    flush_dom(&mut drag_dom, &mut drag_ids);

    dispatch_pointer(
        &mut drag_dom,
        drag_ids.id("drag-tr"),
        "pointerdown",
        TestPointer::down(1, Point::new(10.0, 10.0)),
    );
    flush_dom(&mut drag_dom, &mut drag_ids);

    let drag_html = dioxus_ssr::render(drag_dom.vdom());
    let drag_tr = element_slice_for(&drag_html, "tr", r#"data-test-id="drag-tr""#);
    assert_no_direct_div_or_style_outside_cells(drag_tr, "Draggable(Tr) HoldTimer");
    assert!(
        !drag_tr.contains("data-dragging"),
        "delay activation must not start before 200ms: {drag_tr}"
    );

    advance(&mut drag_dom, &mut drag_ids, Duration::from_millis(200)).await;
    let drag_html = dioxus_ssr::render(drag_dom.vdom());
    let drag_tr = element_slice_for(&drag_html, "tr", r#"data-test-id="drag-tr""#);
    assert!(
        drag_tr.contains(r#"data-dragging="true""#),
        "the hold must start the Draggable(Tr) drag after 200ms: {drag_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(drag_tr, "Draggable(Tr) active drag");

    fn sortable_table_app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                table {
                    SortableGroup::<u32> {
                        as_tag: ElementTag::Tbody,
                        activation: Some(ActivationPolicy::delay(Duration::from_millis(200), 8.0)),
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "sort-tr",
                            td { "sort-row-cell" }
                        }
                    }
                }
            }
        }
    }

    let mut sort_dom = TestDom::new(sortable_table_app);
    let mut sort_ids = ElementIdTracker::default();
    sort_dom.rebuild(&mut sort_ids);
    flush_dom(&mut sort_dom, &mut sort_ids);

    dispatch_pointer(
        &mut sort_dom,
        sort_ids.id("sort-tr"),
        "pointerdown",
        TestPointer::down(2, Point::new(10.0, 10.0)),
    );
    flush_dom(&mut sort_dom, &mut sort_ids);

    let sort_html = dioxus_ssr::render(sort_dom.vdom());
    let sort_tr = element_slice_for(&sort_html, "tr", r#"data-test-id="sort-tr""#);
    assert_no_direct_div_or_style_outside_cells(sort_tr, "SortableItem(Tr) HoldTimer");
    assert!(
        !sort_tr.contains("data-dragging"),
        "delay activation must not start before 200ms: {sort_tr}"
    );

    advance(&mut sort_dom, &mut sort_ids, Duration::from_millis(200)).await;
    let sort_html = dioxus_ssr::render(sort_dom.vdom());
    let sort_tr = element_slice_for(&sort_html, "tr", r#"data-test-id="sort-tr""#);
    assert!(
        sort_tr.contains(r#"data-dragging="true""#),
        "the hold must start the SortableItem(Tr) drag after 200ms: {sort_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(sort_tr, "SortableItem(Tr) active drag");
}

#[test]
fn sortable_list_and_grid_tbody_inside_table_emit_no_div_or_style_direct_children_of_table() {
    fn list_table_app() -> Element {
        rsx! {
            table {
                "data-test-table": "list",
                SortableList {
                    len: 2,
                    as_tag: ElementTag::Tbody,
                    item_tag: ElementTag::Tr,
                    render: move |ix: usize| rsx! { td { "list-row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
    }

    let mut list_dom = TestDom::new(list_table_app);
    list_dom.rebuild_in_place();
    let list_html = dioxus_ssr::render(list_dom.vdom());
    let list_table = element_slice_for(&list_html, "table", r#"data-test-table="list""#);
    assert_no_direct_div_or_style_outside_cells(list_table, "SortableList(Tbody) inside <table>");

    fn grid_table_app() -> Element {
        rsx! {
            table {
                "data-test-table": "grid",
                SortableGrid {
                    len: 2,
                    cols: 2,
                    as_tag: ElementTag::Tbody,
                    item_tag: ElementTag::Tr,
                    render: move |ix: usize| rsx! { td { "grid-row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
    }

    let mut grid_dom = TestDom::new(grid_table_app);
    grid_dom.rebuild_in_place();
    let grid_html = dioxus_ssr::render(grid_dom.vdom());
    let grid_table = element_slice_for(&grid_html, "table", r#"data-test-table="grid""#);
    assert_no_direct_div_or_style_outside_cells(grid_table, "SortableGrid(Tbody) inside <table>");
}

#[test]
fn draggable_and_sortable_item_on_tr_and_li_do_not_clobber_native_role_with_button() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                table {
                    tbody {
                        Draggable::<u32> {
                            payload: 1u32,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "drag-tr",
                            td { "row" }
                        }
                    }
                }
                ul {
                    Draggable::<u32> {
                        payload: 2u32,
                        as_tag: ElementTag::Li,
                        "data-test-id": "drag-li",
                        "item"
                    }
                }
                Draggable::<u32> {
                    payload: 3u32,
                    role: "option",
                    "data-test-id": "drag-option",
                    "option"
                }
            }
            SortableProvider::<u32> {
                table {
                    SortableGroup::<u32> {
                        as_tag: ElementTag::Tbody,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "sort-tr",
                            td { "sort-row" }
                        }
                    }
                }
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 0,
                        role: "option",
                        "data-test-id": "sort-option",
                        "sort-option"
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(dom.vdom());

    let drag_tr = opening_tag_for(&html, r#"data-test-id="drag-tr""#);
    assert!(
        !drag_tr.contains(r#"role="button""#),
        "Draggable(Tr) must not overwrite native row semantics with role=\"button\": {drag_tr}"
    );

    let drag_li = opening_tag_for(&html, r#"data-test-id="drag-li""#);
    assert!(
        !drag_li.contains(r#"role="button""#),
        "Draggable(Li) must not overwrite native listitem semantics with role=\"button\": {drag_li}"
    );

    let sort_tr = opening_tag_for(&html, r#"data-test-id="sort-tr""#);
    assert!(
        !sort_tr.contains(r#"role="button""#),
        "SortableItem(Tr) must not overwrite native row semantics with role=\"button\": {sort_tr}"
    );

    let drag_opt = opening_tag_for(&html, r#"data-test-id="drag-option""#);
    assert!(
        drag_opt.contains(r#"role="option""#) && !drag_opt.contains(r#"role="button""#),
        "caller-supplied role=\"option\" on Draggable must be preserved: {drag_opt}"
    );

    let sort_opt = opening_tag_for(&html, r#"data-test-id="sort-option""#);
    assert!(
        sort_opt.contains(r#"role="option""#) && !sort_opt.contains(r#"role="button""#),
        "caller-supplied role=\"option\" on SortableItem must be preserved: {sort_opt}"
    );
}

#[test]
fn flip_item_td_outside_provider_and_landmark_draggable_roles() {
    let mut failures = Vec::new();

    {
        fn td_app() -> Element {
            rsx! {
                FlipItem {
                    epoch: 0,
                    as_tag: ElementTag::Td,
                    "cell"
                }
            }
        }
        let mut td_dom = TestDom::new(td_app);
        td_dom.rebuild_in_place();
        let td_html = dioxus_ssr::render(td_dom.vdom());
        if !td_html.starts_with("<td") || !td_html.contains("<style") || !td_html.ends_with("</td>")
        {
            failures.push(format!(
                "Part A (FlipItem Td): expected HTML starting with `<td` and containing `<style>` inside `<td>...</td>`, got:\n{td_html}"
            ));
        }

        fn li_app() -> Element {
            rsx! {
                FlipItem {
                    epoch: 0,
                    as_tag: ElementTag::Li,
                    "row"
                }
            }
        }
        let mut li_dom = TestDom::new(li_app);
        li_dom.rebuild_in_place();
        let li_html = dioxus_ssr::render(li_dom.vdom());
        if !li_html.starts_with("<li") || !li_html.contains("<style") || !li_html.ends_with("</li>")
        {
            failures.push(format!(
                "Part A (FlipItem Li): expected HTML starting with `<li` and containing `<style>` inside `<li>...</li>`, got:\n{li_html}"
            ));
        }
    }

    {
        fn roles_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    Draggable::<u32> { payload: 1, as_tag: ElementTag::Article, class: "tag-article", "article" }
                    Draggable::<u32> { payload: 2, as_tag: ElementTag::Section, class: "tag-section", "section" }
                    Draggable::<u32> { payload: 3, as_tag: ElementTag::Nav, class: "tag-nav", "nav" }
                    Draggable::<u32> { payload: 4, as_tag: ElementTag::Main, class: "tag-main", "main" }
                    Draggable::<u32> { payload: 5, as_tag: ElementTag::Aside, class: "tag-aside", "aside" }
                    Draggable::<u32> { payload: 6, as_tag: ElementTag::Header, class: "tag-header", "header" }
                    Draggable::<u32> { payload: 7, as_tag: ElementTag::Footer, class: "tag-footer", "footer" }
                    Draggable::<u32> { payload: 8, as_tag: ElementTag::Div, class: "tag-div", "div" }
                    Draggable::<u32> { payload: 9, as_tag: ElementTag::Span, class: "tag-span", "span" }
                }
            }
        }

        let mut dom = TestDom::new(roles_app);
        dom.rebuild_in_place();
        flush(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());

        for (tag, marker) in [
            ("article", r#"class="tag-article""#),
            ("section", r#"class="tag-section""#),
            ("nav", r#"class="tag-nav""#),
            ("main", r#"class="tag-main""#),
            ("aside", r#"class="tag-aside""#),
            ("header", r#"class="tag-header""#),
            ("footer", r#"class="tag-footer""#),
        ] {
            let open = open_tag_with(&html, tag, marker);
            if open.contains(r#"role="button""#) || open.contains("role=button") {
                failures.push(format!(
                    "Part B (landmark role): <{tag}> must not emit role=\"button\": <{tag} {open}>"
                ));
            }
        }

        for (tag, marker) in [
            ("div", r#"class="tag-div""#),
            ("span", r#"class="tag-span""#),
        ] {
            let open = open_tag_with(&html, tag, marker);
            if !open.contains(r#"role="button""#) {
                failures.push(format!(
                    "Part B (generic role): <{tag}> must emit role=\"button\": <{tag} {open}>"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "FlipItem Td / landmark Draggable role failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn os_boundary_and_autoscroll_components_support_as_tag() {
    fn base_app() -> Element {
        rsx! {
            DndProvider::<u32> {
                ExternalDropZone {
                    as_tag: ElementTag::Section,
                    class: "ext-drop",
                    on_drop: move |_| {},
                    "ext-drop"
                }
                ExternalDragSource {
                    as_tag: ElementTag::Article,
                    class: "ext-drag",
                    content: "hi",
                    "ext-drag"
                }
                FileDropZone {
                    as_tag: ElementTag::Main,
                    class: "file-drop",
                    on_files: move |_| {},
                    "file-drop"
                }
                AutoScroll {
                    as_tag: ElementTag::Ul,
                    class: "auto-scroll",
                    li { "scroll" }
                }
            }
        }
    }

    let mut dom = TestDom::new(base_app);
    dom.rebuild_in_place();
    flush(&mut dom);
    let html = dioxus_ssr::render(dom.vdom());

    let _ = open_tag_with(&html, "section", r#"class="ext-drop""#);
    assert!(html.contains(">ext-drop</section>"), "{html}");

    let _ = open_tag_with(&html, "article", r#"class="ext-drag""#);
    assert!(html.contains(">ext-drag</article>"), "{html}");

    let _ = open_tag_with(&html, "main", r#"class="file-drop""#);
    assert!(html.contains("</main>"), "{html}");

    let _ = open_tag_with(&html, "ul", r#"class="auto-scroll""#);
    assert!(html.contains("<li>scroll</li>"), "{html}");
    assert!(html.contains("</ul>"), "{html}");

    #[cfg(feature = "serde")]
    {
        fn serde_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    TypedDropZone::<u32> {
                        as_tag: ElementTag::Aside,
                        class: "typed-drop",
                        on_drop: move |_| {},
                        "typed-drop"
                    }
                    ul {
                        TypedDragSource::<u32> {
                            as_tag: ElementTag::Li,
                            class: "typed-drag",
                            payload: 7u32,
                            "typed-drag"
                        }
                    }
                }
            }
        }

        let mut serde_dom = TestDom::new(serde_app);
        serde_dom.rebuild_in_place();
        flush(&mut serde_dom);
        let serde_html = dioxus_ssr::render(serde_dom.vdom());

        let _ = open_tag_with(&serde_html, "aside", r#"class="typed-drop""#);
        assert!(serde_html.contains(">typed-drop</aside>"), "{serde_html}");

        let _ = open_tag_with(&serde_html, "li", r#"class="typed-drag""#);
        assert!(serde_html.contains(">typed-drag</li>"), "{serde_html}");
    }
}

#[test]
fn draggable_attrs_merge_with_drop_zone_composes_sorted_tr_attrs() {
    const TR_ZONE: ZoneId = ZoneId::new(42);

    #[derive(Clone, Props)]
    struct MergedTrProps {
        delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
        dnd_out: Rc<Cell<Option<DndContext<u32>>>>,
        registry_out: Rc<Cell<Option<ZoneRegistry<u32>>>>,
    }
    impl PartialEq for MergedTrProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
                && Rc::ptr_eq(&self.dnd_out, &other.dnd_out)
                && Rc::ptr_eq(&self.registry_out, &other.registry_out)
        }
    }

    #[component]
    fn MergedTrRow(props: MergedTrProps) -> Element {
        let dnd = use_dnd::<u32>();
        let registry = use_zone_registry::<u32>();
        props.dnd_out.set(Some(dnd));
        props.registry_out.set(Some(registry));

        let delivered = props.delivered.clone();
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            delivered.borrow_mut().push(outcome);
        });
        let drop = use_drop_zone_attrs(
            DropZoneOptions::new(on_drop)
                .with_id(TR_ZONE)
                .with_label("MergedTr"),
        );
        let drag = use_draggable_attrs(DraggableOptions::new(1u32).with_as_tag(ElementTag::Tr));
        let merged: Vec<Attribute> = drag.merge_with_drop_zone(&drop);
        assert!(
            merged.is_sorted_by_key(|a| (a.name, a.namespace)),
            "merge_with_drop_zone must return attributes sorted by (name, namespace)"
        );

        let row_id = "merged-tr";
        rsx! {
            tr {
                id: "{row_id}",
                class: "merged-tr",
                ..merged,
                td { "Cell" }
                {drag.aux()}
            }
        }
    }

    fn app(props: MergedTrProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                table {
                    tbody {
                        MergedTrRow {
                            delivered: props.delivered,
                            dnd_out: props.dnd_out,
                            registry_out: props.registry_out,
                        }
                    }
                }
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let dnd_out = Rc::new(Cell::new(None::<DndContext<u32>>));
    let registry_out = Rc::new(Cell::new(None::<ZoneRegistry<u32>>));
    let mut dom = TestDom::new_with_props(
        app,
        MergedTrProps {
            delivered: delivered.clone(),
            dnd_out: dnd_out.clone(),
            registry_out: registry_out.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let mut dnd = dnd_out.get().expect("DndContext captured");
    let registry = registry_out.get().expect("ZoneRegistry captured");
    let mut sim = drag_sim::<u32>();

    let idle_html = dioxus_ssr::render(dom.vdom());
    let tbody_slice = &idle_html[idle_html.find("<tbody>").expect("<tbody>")
        ..idle_html.find("</tbody>").expect("</tbody>")];
    assert!(
        !tbody_slice.contains("<div"),
        "merged <tr> inside <tbody> must not emit <div> wrappers: {tbody_slice}"
    );
    let idle_tr = open_tag_with(&idle_html, "tr", r#"class="merged-tr""#);
    assert!(
        idle_tr.contains("touch-action"),
        "merged <tr> must include draggable base_style: <tr {idle_tr}>"
    );
    assert!(
        !idle_tr.contains(r#"role="button""#) && !idle_tr.contains("role=button"),
        "merged <tr> must not emit role=\"button\": <tr {idle_tr}>"
    );

    let expected_rect = Rect::new(10.0, 20.0, 200.0, 40.0);
    dom.in_runtime(|| dnd.request_refocus(1u32));
    assert!(
        dom.in_runtime(|| registry.mounted_handle(TR_ZONE).is_none()),
        "zone handle should be absent prior to mount"
    );
    let reads = Rc::new(Cell::new(0usize));
    dispatch_mounted(
        &mut dom,
        ids.id("merged-tr"),
        TestMounted::new(expected_rect, reads.clone()),
    );
    flush_dom(&mut dom, &mut ids);

    assert!(
        dom.in_runtime(|| registry.mounted_handle(TR_ZONE).is_some()),
        "chained onmounted must invoke drop.on_mounted to record mounted handle"
    );
    assert_eq!(
        dom.in_runtime(|| registry.cached_rect(TR_ZONE)),
        Some(expected_rect),
        "chained onmounted must measure drop zone rect"
    );
    assert!(
        !sim.claim_refocus(dom.vdom(), &1u32),
        "chained onmounted must invoke drag.on_mounted to claim pending refocus"
    );

    sim.pick_up(dom.vdom(), 1u32);
    flush_dom(&mut dom, &mut ids);
    let active_html = dioxus_ssr::render(dom.vdom());
    let active_tr = open_tag_with(&active_html, "tr", r#"class="merged-tr""#);
    assert!(
        active_tr.contains(r#"data-active="true""#),
        "merged <tr> must emit data-active=\"true\": <tr {active_tr}>"
    );
    assert!(
        active_tr.contains(r#"data-dragging="true""#),
        "merged <tr> must emit data-dragging=\"true\": <tr {active_tr}>"
    );
    assert!(
        active_tr.contains("touch-action"),
        "merged <tr> must keep style while dragging: <tr {active_tr}>"
    );
    assert!(
        !active_tr.contains(r#"role="button""#) && !active_tr.contains("role=button"),
        "merged <tr> must keep native role while dragging: <tr {active_tr}>"
    );

    sim.move_to(dom.vdom(), Point::new(100.0, 35.0));
    flush_dom(&mut dom, &mut ids);
    let over_html = dioxus_ssr::render(dom.vdom());
    let over_tr = open_tag_with(&over_html, "tr", r#"class="merged-tr""#);
    assert!(
        over_tr.contains(r#"data-over="true""#),
        "merged <tr> must emit data-over=\"true\" when hovered: <tr {over_tr}>"
    );

    assert_eq!(sim.release(dom.vdom()), Some(TR_ZONE));
    flush_dom(&mut dom, &mut ids);
    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, 1u32);
    assert_eq!(outcomes[0].to, TR_ZONE);
}

#[test]
fn headless_hooks_public_composition_helpers_merge_style_tabindex_onmounted_and_tr_aux() {
    #[derive(Clone, Props)]
    struct TableProps {
        delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
    }
    impl PartialEq for TableProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
        }
    }

    #[component]
    fn ComposedTableRow(delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>) -> Element {
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            delivered.borrow_mut().push(outcome);
        });
        let on_click = Callback::new(move |_evt: MouseEvent| {});

        let zone = use_drop_zone_attrs(DropZoneOptions::new(on_drop).with_label("CustomTr"));
        let drag = use_draggable_attrs(
            DraggableOptions::new(10u32)
                .with_as_tag(ElementTag::Tr)
                .with_tabindex(-1)
                .with_on_click(on_click),
        );

        let base_style: &'static str = drag.base_style();
        let combined_style = format!("background: red; {base_style}");
        let mut merged_attrs: Vec<Attribute> = drag.attrs_without_mounted_or_style();
        merged_attrs.extend(zone.data_attrs());
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
        let aux = drag.aux_for_tag(ElementTag::Tr);

        rsx! {
            tr {
                class: "custom-tr",
                style: "{combined_style}",
                onmounted: move |evt: Event<MountedData>| {
                    let mounted = evt.data();
                    zone.on_mounted(mounted.clone());
                    drag.on_mounted(mounted);
                },
                ..merged_attrs,
                {aux}
                td { "Custom Row" }
            }
        }
    }

    #[component]
    fn RoleOverrideItem() -> Element {
        let drag = use_draggable_attrs(DraggableOptions::new(20u32).with_role("option"));
        rsx! {
            div {
                class: "role-override",
                ..drag.attrs(),
                {drag.aux()}
                "Option Item"
            }
        }
    }

    fn app(props: TableProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                table {
                    tbody {
                        ComposedTableRow { delivered: props.delivered }
                    }
                }
                RoleOverrideItem {}
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        TableProps {
            delivered: delivered.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(dom.vdom());
    let tr_tag = open_tag_with(&idle_html, "tr", r#"class="custom-tr""#);
    assert!(
        tr_tag.contains("background: red;") && tr_tag.contains("touch-action"),
        "merged style must preserve caller background alongside touch-action: <tr {tr_tag}>"
    );
    assert!(
        tr_tag.contains("tabindex=-1") || tr_tag.contains(r#"tabindex="-1""#),
        "explicit tabindex=-1 must be preserved: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains("tabindex=0") && !tr_tag.contains(r#"tabindex="0""#),
        "tabindex=-1 must not be clobbered to 0: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains(r#"role="button""#) && !tr_tag.contains("role=button"),
        "role=\"button\" must not be emitted on <tr>: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains("data-active") && !tr_tag.contains("data-over"),
        "idle <tr> must omit active/over attributes: <tr {tr_tag}>"
    );

    let tbody_slice =
        &idle_html[idle_html.find("<tbody>").unwrap()..idle_html.find("</tbody>").unwrap()];
    assert!(
        !tbody_slice.contains("<div"),
        "composed <tr> inside <tbody> must not emit <div> wrappers: {tbody_slice}"
    );

    let role_tag = open_tag_with(&idle_html, "div", r#"class="role-override""#);
    assert!(
        role_tag.contains(r#"role="option""#),
        "with_role(\"option\") must emit role=\"option\": <div {role_tag}>"
    );

    let mut sim = drag_sim::<u32>();
    let tr_zone = sim.place_by_label(dom.vdom(), "CustomTr", Rect::new(0.0, 0.0, 240.0, 40.0));

    sim.pick_up(dom.vdom(), 99u32);
    flush(&mut dom);
    let active_html = dioxus_ssr::render(dom.vdom());
    let active_tr = open_tag_with(&active_html, "tr", r#"class="custom-tr""#);
    assert!(
        active_tr.contains(r#"data-active="true""#) && !active_tr.contains("data-over"),
        "dragging must emit data-active=\"true\" without data-over before hover: <tr {active_tr}>"
    );

    sim.move_to(dom.vdom(), Point::new(120.0, 20.0));
    flush(&mut dom);
    let over_html = dioxus_ssr::render(dom.vdom());
    let over_tr = open_tag_with(&over_html, "tr", r#"class="custom-tr""#);
    assert!(
        over_tr.contains(r#"data-active="true""#) && over_tr.contains(r#"data-over="true""#),
        "hovering custom <tr> must emit data-active and data-over: <tr {over_tr}>"
    );

    assert_eq!(sim.release(dom.vdom()), Some(tr_zone));
    flush(&mut dom);

    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, 99u32);
    assert_eq!(outcomes[0].to, tr_zone);
}

#[test]
fn flip_item_and_selectable_draggable_support_as_tag() {
    fn app() -> Element {
        let selection = use_selection::<u32>();
        rsx! {
            DndProvider::<Vec<u32>> {
                ul {
                    class: "flip-list",
                    FlipItem {
                        epoch: 0,
                        as_tag: ElementTag::Li,
                        class: "flip-li",
                        "row"
                    }
                }
                ul {
                    class: "sel-list",
                    SelectableDraggable::<u32> {
                        item: 1,
                        selection,
                        as_tag: ElementTag::Li,
                        class: "sel-li",
                        "sel"
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(dom.vdom());
    let flip_tag = open_tag_with(&html, "li", r#"class="flip-li""#);
    assert!(
        flip_tag.contains("data-dnd-motion"),
        "FlipItem <li> must preserve data-dnd-motion: <li {flip_tag}>"
    );
    let sel_tag = open_tag_with(&html, "li", r#"class="sel-li""#);
    assert!(
        !sel_tag.contains("data-selected"),
        "unselected SelectableDraggable <li> must omit data-selected: <li {sel_tag}>"
    );
    assert!(
        html.contains(r#"<ul class="flip-list"><li "#) && html.contains(">row</li></ul>"),
        "FlipItem must render directly as <li> inside <ul>: {html}"
    );
    assert!(
        html.contains(r#"<ul class="sel-list"><li "#) && html.contains("sel"),
        "SelectableDraggable must render directly as <li> inside <ul>: {html}"
    );
}

#[test]
fn semantic_table_sortable_group_tbody_and_item_tr_have_zero_div_wrappers() {
    const TABLE_GROUP: SortableGroupId = SortableGroupId::new(60);

    fn app() -> Element {
        let mut rows = use_signal(|| vec![1u32, 2, 3]);
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                table {
                    thead {
                        tr { th { "Row" } }
                    }
                    SortableGroup::<u32> {
                        id: TABLE_GROUP,
                        label: "TableBody",
                        as_tag: ElementTag::Tbody,
                        class: "task-tbody",
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            apply_reorder(&mut rows.write(), &ev);
                        },
                        for (pos, row_id) in rows.read().iter().copied().enumerate() {
                            SortableItem::<u32> {
                                key: "{row_id}",
                                id: row_id,
                                position: pos,
                                label: format!("Row {row_id}"),
                                as_tag: ElementTag::Tr,
                                class: "row-{row_id}",
                                td { "Cell-{row_id}" }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(dom.vdom());
    let tbody_start = html.find("<tbody").expect("<tbody> rendered");
    let tbody_end = html.find("</tbody>").expect("</tbody> rendered");
    let tbody_inner = &html[tbody_start..tbody_end];
    assert!(
        tbody_inner.contains(r#"class="task-tbody""#)
            && tbody_inner.contains(r#"data-sortable-group="true""#),
        "tbody missing attributes: {tbody_inner}"
    );
    assert_eq!(
        tbody_inner.matches("<tr ").count(),
        3,
        "expected 3 <tr> rows inside <tbody>: {tbody_inner}"
    );
    assert!(
        !tbody_inner.contains("<div"),
        "<tbody> must contain zero nested <div> wrappers: {tbody_inner}"
    );
    assert!(
        tbody_inner.contains("<td>Cell-1</td>")
            && tbody_inner.contains("<td>Cell-2</td>")
            && tbody_inner.contains("<td>Cell-3</td>"),
        "{tbody_inner}"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _body = sim.place_by_label(dom.vdom(), "TableBody", Rect::new(0.0, 0.0, 300.0, 150.0));
    let _r1 = sim.place_by_label(dom.vdom(), "Row 1", Rect::new(0.0, 0.0, 300.0, 40.0));
    let _r2 = sim.place_by_label(dom.vdom(), "Row 2", Rect::new(0.0, 40.0, 300.0, 40.0));
    let r3 = sim.place_by_label(dom.vdom(), "Row 3", Rect::new(0.0, 80.0, 300.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(TABLE_GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(150.0, 115.0));
    assert_eq!(sim.release(dom.vdom()), Some(r3));
    flush(&mut dom);

    let reordered = dioxus_ssr::render(dom.vdom());
    let c2 = reordered.find("Cell-2").expect("Cell-2");
    let c3 = reordered.find("Cell-3").expect("Cell-3");
    let c1 = reordered.find("Cell-1").expect("Cell-1");
    assert!(c2 < c3 && c3 < c1, "unexpected table order: {reordered}");
    let reordered_tbody =
        &reordered[reordered.find("<tbody").unwrap()..reordered.find("</tbody>").unwrap()];
    assert!(!reordered_tbody.contains("<div"), "{reordered_tbody}");
}

#[test]
fn semantic_ul_li_sortable_list_driven_by_sort_sim_probe() {
    fn app() -> Element {
        let mut items = use_signal(|| vec!["Alpha", "Beta", "Gamma"]);
        rsx! {
            SortSimProbe {
                SortableList {
                    len: items.read().len(),
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    class: "semantic-ul",
                    render: move |ix: usize| rsx! { "{items.read()[ix]}" },
                    on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let initial = dioxus_ssr::render(dom.vdom());
    let ul_start = initial.find("<ul ").expect("<ul> rendered");
    let ul = &initial[ul_start..ul_start + initial[ul_start..].find('>').expect("tag closes")];
    assert!(ul.contains(r#"class="semantic-ul""#), "{initial}");
    assert_eq!(initial.matches("<li ").count(), 3, "{initial}");
    assert!(!initial.contains("<div"), "{initial}");

    assert!(dom.with_vdom_mut(|vdom| simulate_sort(vdom, 0, 2)));
    let reordered = dioxus_ssr::render(dom.vdom());
    let beta = reordered.find("Beta</li>").expect("Beta");
    let gamma = reordered.find("Gamma</li>").expect("Gamma");
    let alpha = reordered.find("Alpha</li>").expect("Alpha");
    assert!(
        beta < gamma && gamma < alpha,
        "unexpected order: {reordered}"
    );
    assert!(!reordered.contains("<div"), "{reordered}");
}

#[derive(Debug, Clone, PartialEq)]
struct HeadlessPayload(u32);

#[test]
fn headless_use_draggable_attrs_and_use_drop_zone_attrs_on_article_and_section() {
    #[derive(Clone, Props)]
    struct HeadlessProps {
        delivered: Rc<RefCell<Vec<DropOutcome<HeadlessPayload>>>>,
        world_slot: Rc<Cell<Option<DndWorld<HeadlessPayload>>>>,
    }
    impl PartialEq for HeadlessProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
                && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    #[component]
    fn ArticleCard(payload: HeadlessPayload) -> Element {
        let drag = use_draggable_attrs(
            DraggableOptions::new(payload.clone())
                .with_drag_id(DragId::new(42))
                .with_label("Card"),
        );
        rsx! {
            article {
                class: "custom-article",
                ..drag.attrs(),
                {drag.aux()}
                "Card {payload.0}"
            }
        }
    }

    #[component]
    fn SectionBin(
        label: &'static str,
        class_name: &'static str,
        min_value: u32,
        delivered: Rc<RefCell<Vec<DropOutcome<HeadlessPayload>>>>,
    ) -> Element {
        let on_drop = EventHandler::new(move |outcome: DropOutcome<HeadlessPayload>| {
            delivered.borrow_mut().push(outcome);
        });
        let accepts = Callback::new(move |q: DropQuery<HeadlessPayload>| q.payload.0 >= min_value);
        let zone = use_drop_zone_attrs(
            DropZoneOptions::new(on_drop)
                .with_label(label)
                .with_accepts(accepts),
        );
        rsx! {
            section {
                class: class_name,
                ..zone.attrs(),
                "{label}"
            }
        }
    }

    fn app(props: HeadlessProps) -> Element {
        let world = use_dnd_world::<HeadlessPayload>();
        props.world_slot.set(Some(world));
        rsx! {
            DndProvider::<HeadlessPayload> {
                DragSimProbe::<HeadlessPayload> {}
                ArticleCard { payload: HeadlessPayload(42) }
                SectionBin {
                    label: "AcceptSection",
                    class_name: "sec-accept",
                    min_value: 10,
                    delivered: props.delivered.clone(),
                }
                SectionBin {
                    label: "RejectSection",
                    class_name: "sec-reject",
                    min_value: 100,
                    delivered: props.delivered,
                }
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let world_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        HeadlessProps {
            delivered: delivered.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle = dioxus_ssr::render(dom.vdom());
    assert!(
        !idle.contains("<div"),
        "headless hooks must not emit <div> wrappers: {idle}"
    );
    assert!(
        idle.contains("<article ") && idle.contains("<section "),
        "{idle}"
    );
    assert!(
        !idle.contains("data-active")
            && !idle.contains("data-over")
            && !idle.contains("data-rejected")
            && !idle.contains("data-dragging"),
        "{idle}"
    );

    let world = world_slot.get().expect("world mounted");
    dom.in_runtime(|| {
        world.context().start_with_id(
            DragId::new(42),
            DragStart::new(HeadlessPayload(42), Point::new(10.0, 10.0)),
        );
    });
    flush(&mut dom);
    let dragging_html = dioxus_ssr::render(dom.vdom());
    let article_tag = open_tag_with(&dragging_html, "article", r#"class="custom-article""#);
    assert!(
        article_tag.contains(r#"data-dragging="true""#),
        "<article {article_tag}>"
    );
    dom.in_runtime(|| world.context().cancel());
    flush(&mut dom);

    let mut sim = drag_sim::<HeadlessPayload>();
    let accept_zone = sim.place_by_label(
        dom.vdom(),
        "AcceptSection",
        Rect::new(0.0, 0.0, 120.0, 80.0),
    );
    let _reject_zone = sim.place_by_label(
        dom.vdom(),
        "RejectSection",
        Rect::new(160.0, 0.0, 120.0, 80.0),
    );

    sim.pick_up(dom.vdom(), HeadlessPayload(42));
    sim.move_to(dom.vdom(), Point::new(200.0, 40.0));
    flush(&mut dom);

    let rej_html = dioxus_ssr::render(dom.vdom());
    let accept_tag = open_tag_with(&rej_html, "section", r#"class="sec-accept""#);
    let reject_tag = open_tag_with(&rej_html, "section", r#"class="sec-reject""#);
    assert!(
        accept_tag.contains(r#"data-active="true""#)
            && !accept_tag.contains("data-over")
            && !accept_tag.contains("data-rejected"),
        "<section {accept_tag}>"
    );
    assert!(
        reject_tag.contains(r#"data-rejected="true""#)
            && !reject_tag.contains("data-active")
            && !reject_tag.contains("data-over"),
        "<section {reject_tag}>"
    );

    sim.move_to(dom.vdom(), Point::new(60.0, 40.0));
    flush(&mut dom);

    let acc_html = dioxus_ssr::render(dom.vdom());
    let accept_over = open_tag_with(&acc_html, "section", r#"class="sec-accept""#);
    let reject_after = open_tag_with(&acc_html, "section", r#"class="sec-reject""#);
    assert!(
        accept_over.contains(r#"data-active="true""#)
            && accept_over.contains(r#"data-over="true""#)
            && !accept_over.contains("data-rejected"),
        "<section {accept_over}>"
    );
    assert!(
        !reject_after.contains("data-rejected"),
        "<section {reject_after}>"
    );

    assert_eq!(sim.release(dom.vdom()), Some(accept_zone));
    flush(&mut dom);

    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, HeadlessPayload(42));
    assert_eq!(outcomes[0].to, accept_zone);
}
