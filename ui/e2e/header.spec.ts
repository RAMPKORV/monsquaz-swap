import { spawn, type ChildProcess } from "node:child_process";
import { createServer } from "node:net";
import { expect, test as base } from "./support";

/**
 * MSW-275: the header must survive the app's own minimum window.
 *
 * The demo bundle runs on the Vite dev server, so the test needs no bridge and
 * no build. Three widths prove the title keeps whole words and every header
 * control stays inside the window.
 */

async function freePort(): Promise<number> {
  return new Promise((done, fail) => {
    const server = createServer();
    server.on("error", fail);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => done(port));
    });
  });
}

async function waitFor(url: string, child: ChildProcess) {
  for (let attempt = 0; attempt < 120; attempt += 1) {
    if (child.exitCode !== null) {
      throw new Error(`the demo server exited with ${child.exitCode}`);
    }
    try {
      const response = await fetch(url);
      if (response.ok) {
        return;
      }
    } catch {
      // The server is not listening yet.
    }
    await new Promise((done) => setTimeout(done, 250));
  }
  throw new Error(`the demo server did not answer at ${url}`);
}

const test = base.extend<{ demo: string }>({
  demo: async ({}, use) => {
    const port = await freePort();
    const child = spawn(
      "./node_modules/.bin/vite",
      ["--host", "127.0.0.1", "--port", String(port), "--strictPort"],
      {
        cwd: process.cwd(),
        env: { ...process.env, VITE_DEMO: "1" },
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
    const url = `http://127.0.0.1:${port}`;
    try {
      await waitFor(`${url}/`, child);
      await use(url);
    } finally {
      child.kill("SIGTERM");
    }
  },
});

const LONG_NAME = "view=mission&state=long";

test("the title keeps whole words at the app's minimum window", async ({ page, demo }) => {
  await page.setViewportSize({ width: 1024, height: 820 });
  await page.goto(`${demo}/?demo=1&static=1&${LONG_NAME}`);
  const title = page.locator(".page-header h1");
  await expect(title).toBeVisible();
  const box = await title.boundingBox();
  // 1024: the title is the wide column, never one character per line.
  expect(box!.width).toBeGreaterThan(400);
  // Two lines, then an ellipsis. One character per line was 1710 px tall.
  expect(box!.height).toBeLessThan(80);
});

for (const [width, height] of [
  [1024, 820],
  [768, 900],
  [360, 800],
] as const) {
  test(`every header action stays in the window at ${width} px`, async ({ page, demo }) => {
    await page.setViewportSize({ width, height });
    await page.goto(`${demo}/?demo=1&static=1&${LONG_NAME}`);
    const actions = page.locator(".page-header__actions button");
    // Pause the event. D-123: the handover sheet sits in the Host files card.
    await expect(actions).toHaveCount(1);
    const count = await actions.count();
    for (let index = 0; index < count; index += 1) {
      const button = actions.nth(index);
      await expect(button).toBeVisible();
      const box = await button.boundingBox();
      expect(box!.x).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width).toBeLessThanOrEqual(width + 0.5);
    }
    // No control hides behind a sideways scroll that the page does not offer.
    const scrollWidth = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(scrollWidth).toBeLessThanOrEqual(width);
  });
}

test("the action row wraps below the title up to 1180 px", async ({ page, demo }) => {
  await page.setViewportSize({ width: 1024, height: 820 });
  await page.goto(`${demo}/?demo=1&static=1&${LONG_NAME}`);
  const title = await page.locator(".page-header h1").boundingBox();
  const actions = await page.locator(".page-header__actions").boundingBox();
  expect(actions!.y).toBeGreaterThanOrEqual(title!.y + title!.height);
});

test("the action row stays beside the title above 1180 px", async ({ page, demo }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`${demo}/?demo=1&static=1&${LONG_NAME}`);
  const title = await page.locator(".page-header h1").boundingBox();
  const actions = await page.locator(".page-header__actions").boundingBox();
  expect(actions!.y).toBeLessThan(title!.y + title!.height);
  expect(actions!.x).toBeGreaterThan(title!.x + title!.width);
});

// scenario: The phase stepper labels stay visible at 640 px and 200% zoom
test("the phase stepper labels stay visible at 640 px and 200% zoom", async ({ page, demo }) => {
  // 640 px is the CSS width of a 1280 px window at 200% zoom.
  await page.setViewportSize({ width: 640, height: 400 });
  await page.goto(`${demo}/?demo=1&static=1&view=mission&state=join-late`);
  const steps = page.locator(".phase-stepper__step");
  await expect(steps).toHaveCount(4);
  await expect(steps.nth(1)).toHaveText(/Round 1 · joining/);
  for (let index = 0; index < 4; index += 1) {
    const step = steps.nth(index);
    await expect(step).toBeVisible();
    const box = await step.boundingBox();
    expect(box!.width).toBeGreaterThan(0);
    expect(box!.height).toBeGreaterThan(20);
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(640.5);
  }
});
