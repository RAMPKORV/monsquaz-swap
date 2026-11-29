// Screenshot one review state with Playwright. capture.sh uses this for
// states that open a positioned popup on load (the People row menu): a
// headless --screenshot fires before the layout settles, Playwright waits.
// Usage: node ui/scripts/pw-shot.mjs <url> <width> <height> <out.png>
import { chromium } from "@playwright/test";

const [url, width, height, out] = process.argv.slice(2);
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_PATH || undefined,
  args: ["--no-sandbox", "--disable-gpu", "--hide-scrollbars"],
});
try {
  const page = await browser.newPage({
    viewport: { width: Number(width), height: Number(height) },
  });
  await page.goto(url, { waitUntil: "networkidle" });
  await page.evaluate(() => document.fonts.ready);
  // Two frames: the menu places itself again after the layout settles.
  await page.evaluate(
    () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
  );
  await page.screenshot({ path: out });
} finally {
  await browser.close();
}
