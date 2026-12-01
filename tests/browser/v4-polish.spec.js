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
