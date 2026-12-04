// A live canvas preview drawn from the zone's cached rect
// (examples/regressions.rs, LiveCanvasPreviewFixture): page scrolling, before
// or during a drag, must never pull the chip away from the pointer or move
// where it lands.
const { test, expect } = require("@playwright/test");

async function openScrolled(page) {
  await page.goto("/dioxus-dnd/", { waitUntil: "domcontentloaded" });
  const chip = page.locator("#lc-chip");
  await expect(chip).toBeVisible({ timeout: 60_000 });
  // The zone was measured at load; reaching it scrolls the page.
  await chip.scrollIntoViewIfNeeded();
  expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(100);
  return chip;
}

// Largest x/y distance between the chip and where `pointer` holds it.
async function offFromPointer(chip, pointer, grab) {
  const box = await chip.boundingBox();
  return Math.max(Math.abs(box.x - (pointer.x - grab.x)), Math.abs(box.y - (pointer.y - grab.y)));
}

test("the page scrolling mid-drag keeps the chip under the pointer and the drop where it is released", async ({
  page,
}) => {
  const chip = await openScrolled(page);
  const before = await chip.boundingBox();
  const grab = { x: 20, y: 20 };
  const press = { x: before.x + grab.x, y: before.y + grab.y };
  await page.mouse.move(press.x, press.y);
  await page.mouse.down();
  await page.mouse.move(press.x + 30, press.y + 10, { steps: 1 });
  await expect(chip).toHaveAttribute("data-dragging", "true");
  // Low in the 240px canvas, so the pointer is still over it after the page
  // carries the canvas down.
  const pointer = { x: press.x + 30, y: press.y + 120 };
  await page.mouse.move(pointer.x, pointer.y, { steps: 4 });
  await expect.poll(() => offFromPointer(chip, pointer, grab)).toBeLessThanOrEqual(2);

  // The page moves under a still pointer.
  const scrolledFrom = await page.evaluate(() => window.scrollY);
  await page.mouse.wheel(0, -100);
  await expect
    .poll(() => page.evaluate(() => window.scrollY))
    .toBeLessThan(scrolledFrom - 60);
  await expect.poll(() => offFromPointer(chip, pointer, grab), { timeout: 2_000 }).toBeLessThanOrEqual(2);

  await page.mouse.up();
  await expect.poll(() => offFromPointer(chip, pointer, grab), { timeout: 2_000 }).toBeLessThanOrEqual(2);
});

test("a canvas drag that starts after the page scrolled draws the chip under the pointer", async ({
  page,
}) => {
  const chip = await openScrolled(page);
  const before = await chip.boundingBox();
  const press = { x: before.x + 20, y: before.y + 20 };
  await page.mouse.move(press.x, press.y);
  await page.mouse.down();
  // One move past the 8px threshold starts the drag; no later move may be
  // needed for the chip to catch up.
  await page.mouse.move(press.x + 30, press.y + 20, { steps: 1 });
  await expect(chip).toHaveAttribute("data-dragging", "true");

  await expect
    .poll(
      async () => {
        const now = await chip.boundingBox();
        return Math.max(Math.abs(now.x - (before.x + 30)), Math.abs(now.y - (before.y + 20)));
      },
      { timeout: 2_000 },
    )
    .toBeLessThanOrEqual(2);
  await page.mouse.up();
});
