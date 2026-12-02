// Real-browser verification for 4.0 polish fixes:
// - SortableList in-rail z-index stacking and mid-drag direction reversal
// - SelectableDraggable Shift+click range selection with SelectionOrder
// - FlipItem inside DndProvider emitting zero sibling <style> elements
// - AutoScroll 60Hz clock ticks not re-rendering AutoScroll's children
const { test, expect } = require("@playwright/test");

async function openSection(page, heading) {
  await page.goto("/dioxus-dnd/", { waitUntil: "domcontentloaded" });
  await expect(page.getByRole("heading", { name: "Regressions" })).toBeVisible({
    timeout: 60_000,
  });
  await page
    .locator("section", { has: page.getByRole("heading", { name: heading }) })
    .scrollIntoViewIfNeeded();
}

test("SortableList in-rail drag elevates dragged row and reverses direction accurately", async ({
  page,
}) => {
  await openSection(page, "In-rail direction reversal");
  const rowA = page.locator("#inrail-row-A");
  const rowB = page.locator("#inrail-row-B");
  const rowC = page.locator("#inrail-row-C");
  const status = page.locator("#inrail-status");

  const boxA = await rowA.boundingBox();
  const boxB = await rowB.boundingBox();
  const boxC = await rowC.boundingBox();

  await page.mouse.move(boxA.x + boxA.width / 2, boxA.y + boxA.height / 2);
  await page.mouse.down();
  // Cross threshold and drag down past C's midpoint.
  await page.mouse.move(boxC.x + boxC.width / 2, boxC.y + boxC.height * 0.75, {
    steps: 8,
  });

  // In-rail dragged wrapper must establish a raised stacking context above siblings.
  const style = await rowA.evaluate((el) => {
    const cs = getComputedStyle(el.parentElement);
    return { position: cs.position, zIndex: cs.zIndex };
  });
  expect(style.position).toBe("relative");
  expect(Number(style.zIndex)).toBeGreaterThanOrEqual(10);

  // Reverse upward into B's upper half and drop; row A must settle at index 1.
  await page.mouse.move(boxB.x + boxB.width / 2, boxB.y + boxB.height * 0.25, {
    steps: 6,
  });
  await page.mouse.up();

  await expect(status).toHaveAttribute("data-order", "B,A,C,D");
});

test("SelectableDraggable with SelectionOrder handles Shift+click range and batch drop", async ({
  page,
}) => {
  await openSection(page, "SelectionOrder range drag");
  const row1 = page.locator("#selorder-1");
  const row2 = page.locator("#selorder-2");
  const row3 = page.locator("#selorder-3");
  const row4 = page.locator("#selorder-4");
  const zone = page.locator(".selorder-zone");
  const status = page.locator("#selorder-status");

  await row1.click();
  await row3.click({ modifiers: ["Shift"] });

  await expect(row1).toHaveAttribute("data-selected", "true");
  await expect(row2).toHaveAttribute("data-selected", "true");
  await expect(row3).toHaveAttribute("data-selected", "true");
  await expect(row4).not.toHaveAttribute("data-selected", "true");
  await expect(status).toHaveAttribute("data-selected", "1,2,3");

  const from = await row2.boundingBox();
  const to = await zone.boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 10 });
  await page.mouse.up();

  await expect(status).toHaveAttribute("data-landed", "1,2,3");
});

test("FlipItem inside DndProvider emits no sibling style tags and preserves :first-child", async ({
  page,
}) => {
  await openSection(page, "FlipItem sibling style isolation");

  const result = await page.evaluate(() => {
    const list = document.querySelector("#flip-provider-list");
    const styles = list.querySelectorAll(":scope > style").length;
    const first = list.querySelector(":scope > :first-child");
    return {
      styles,
      firstHasItem0: Boolean(first && first.querySelector("#flip-prov-0")),
    };
  });

  expect(result.styles).toBe(0);
  expect(result.firstHasItem0).toBe(true);
});

test("AutoScroll 60Hz clock ticks scroll without re-rendering AutoScroll children", async ({
  page,
}) => {
  await openSection(page, "AutoScroll clock isolation");
  const drag = page.locator("#autoscroll-iso-drag");
  const box = page.locator("#autoscroll-iso-box");
  const child = page.locator("#autoscroll-iso-child");

  await expect(child).toHaveAttribute("data-renders", "1");

  const from = await drag.boundingBox();
  const target = await box.boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  // Hold near the bottom edge so AutoScroll ticks multiple frames.
  await page.mouse.move(target.x + target.width / 2, target.y + target.height - 10, {
    steps: 8,
  });

  await expect
    .poll(() => box.evaluate((el) => el.scrollTop), { timeout: 5_000 })
    .toBeGreaterThan(20);

  await page.mouse.up();
  await expect(child).toHaveAttribute("data-renders", "1");
});

test("Semantic table ElementTag reorders th columns and tr rows with zero foster parenting", async ({
  page,
}) => {
  await openSection(page, "Semantic table reorder");
  const status = page.locator("#sem-table-status");

  const structure = await page.evaluate(() => {
    const wrap = document.querySelector("#sem-table-wrap");
    const childTags = Array.from(wrap.children).map((el) => el.tagName);
    return { childTags };
  });
  expect(structure.childTags).toEqual(["TABLE"]);

  // Reorder column 10 after column 20 horizontally.
  const th10 = await page.locator("#sem-th-10").boundingBox();
  const th20 = await page.locator("#sem-th-20").boundingBox();
  expect(th10.width).toBeGreaterThan(20);
  await page.mouse.move(th10.x + th10.width / 2, th10.y + th10.height / 2);
  await page.mouse.down();
  await page.mouse.move(th20.x + th20.width * 0.8, th20.y + th20.height / 2, {
    steps: 8,
  });
  await page.mouse.up();
  await expect(status).toHaveAttribute("data-cols", "20,10,30");

  // Reorder row 1 after row 2 vertically.
  const tr1 = await page.locator("#sem-tr-1").boundingBox();
  const tr2 = await page.locator("#sem-tr-2").boundingBox();
  expect(tr1.height).toBeGreaterThan(20);
  await page.mouse.move(tr1.x + tr1.width / 2, tr1.y + tr1.height / 2);
  await page.mouse.down();
  await page.mouse.move(tr2.x + tr2.width / 2, tr2.y + tr2.height * 0.8, {
    steps: 8,
  });
  await page.mouse.up();
  await expect(status).toHaveAttribute("data-rows", "2,1,3");
});

test("TreeNodeTarget spring-expands collapsed folder, projects X-outdent depth, and marks cycle data-rejected", async ({
  page,
}) => {
  await openSection(page, "Tree spring expand and outdent");
  const status = page.locator("#tree-spring-status");
  const folder = page.locator("#tree-row-1");
  const leafDrag = page.locator("#tree-drag-3");

  await expect(status).toHaveAttribute("data-collapsed", "true");
  await expect(page.locator("#tree-row-2")).toHaveCount(0);

  const from = await leafDrag.boundingBox();
  const folderBox = await folder.boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  // Hover Into band (center) of collapsed folder to fire CSS animationend spring-expand.
  await page.mouse.move(
    folderBox.x + folderBox.width / 2,
    folderBox.y + folderBox.height / 2,
    { steps: 8 },
  );

  const childRow = page.locator("#tree-row-2");
  await expect(childRow).toBeVisible({ timeout: 3_000 });
  await expect(status).toHaveAttribute("data-collapsed", "false");

  // Move to newly mounted child row's bottom After band near left edge (x + 4 < 24px) to outdent to depth 0.
  const childBox = await childRow.boundingBox();
  await page.mouse.move(childBox.x + 4, childBox.y + childBox.height * 0.88, {
    steps: 8,
  });
  await expect(childRow).toHaveAttribute("data-intent", "after");
  await expect(childRow).toHaveAttribute("data-target-depth", "0");
  await page.mouse.up();
  await expect(status).toHaveAttribute("data-last-depth", "0");

  // Dragging Folder (1) onto its own descendant Child (2) must emit data-rejected="true".
  const folderDragBox = await page.locator("#tree-drag-1").boundingBox();
  const childBox2 = await childRow.boundingBox();
  await page.mouse.move(
    folderDragBox.x + folderDragBox.width / 2,
    folderDragBox.y + folderDragBox.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(
    childBox2.x + childBox2.width / 2,
    childBox2.y + childBox2.height / 2,
    { steps: 8 },
  );
  await expect(childRow).toHaveAttribute("data-rejected", "true");
  await page.mouse.up();
});

test("SortableGroup live_preview translates displaced items and auto-settles SortableItem", async ({
  page,
}) => {
  await openSection(page, "SortableGroup live preview and settle");
  const item1 = page.locator("#sg-live-1");
  const item2 = page.locator("#sg-live-2");
  const status = page.locator("#sg-live-status");

  const box1 = await item1.boundingBox();
  const box2 = await item2.boundingBox();
  await page.mouse.move(box1.x + box1.width / 2, box1.y + box1.height / 2);
  await page.mouse.down();
  await page.mouse.move(box2.x + box2.width / 2, box2.y + box2.height * 0.8, {
    steps: 8,
  });

  await expect
    .poll(() =>
      item2.evaluate((el) => getComputedStyle(el).transform !== "none"),
    )
    .toBe(true);

  await page.mouse.up();
  await expect(status).toHaveAttribute("data-order", "2,1,3");
  await expect(status).toHaveAttribute("data-settled", "1", { timeout: 3_000 });
  // Displaced item must reset inline transform to none after drop under dioxus-web.
  await expect
    .poll(() => item2.evaluate((el) => getComputedStyle(el).transform))
    .toBe("none");
});

test("DragOverlay modifiers lock orthogonal axis to origin and clamp inside window", async ({
  page,
}) => {
  await openSection(page, "DragOverlay modifiers");
  const src = page.locator("#mod-src");
  const overlay = page.locator("#mod-overlay");

  const srcBox = await src.boundingBox();
  await page.mouse.move(srcBox.x + srcBox.width / 2, srcBox.y + srcBox.height / 2);
  await page.mouse.down();
  // Drag diagonally right and down; RestrictToAxis(Horizontal) must keep Y at pickup origin.
  await page.mouse.move(srcBox.x + srcBox.width / 2 + 60, srcBox.y + 120, {
    steps: 8,
  });

  await expect(overlay).toBeVisible();
  const movedBox = await overlay.boundingBox();
  expect(Math.abs(movedBox.y - srcBox.y)).toBeLessThanOrEqual(1.5);
  expect(movedBox.x).toBeGreaterThan(srcBox.x + 40);

  // Drag past the left viewport edge; KeepInsideWindow clamps overlay.x >= 0.
  await page.mouse.move(2, srcBox.y + 80, { steps: 8 });
  const clampedBox = await overlay.boundingBox();
  expect(clampedBox.x).toBeGreaterThanOrEqual(-0.5);
  expect(Math.abs(clampedBox.y - srcBox.y)).toBeLessThanOrEqual(1.5);

  await page.mouse.up();
});
