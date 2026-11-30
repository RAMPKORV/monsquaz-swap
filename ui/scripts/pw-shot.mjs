// Screenshot one review state with Playwright. capture.sh uses this for
// states that open a positioned popup on load (the People row menu) or that
// need the page scrolled (the sticky footer at the end of the wizard): a
// headless --screenshot fires before the layout settles, Playwright waits.
// Usage: node ui/scripts/pw-shot.mjs <url> <width> <height> <out.png> [bottom]
import { chromium } from "@playwright/test";

const [url, width, height, out, scroll] = process.argv.slice(2);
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
  if (scroll === "bottom") {
    // The demo data can land after networkidle. Scroll only when the main
    // region is taller than its viewport, or the scroll lands at 0 and the
    // shot is a duplicate of the top.
    await page
      .waitForFunction(
        () => {
          const content = document.querySelector(".content");
          return !!content && content.scrollHeight > content.clientHeight + 8;
        },
        undefined,
        { timeout: 15000 },
      )
      .catch(() => {});
    await page.evaluate(() => {
      const content = document.querySelector(".content");
      if (content) content.scrollTop = content.scrollHeight;
    });
    await page.waitForTimeout(150);
  }
  // Two frames: the menu places itself again after the layout settles.
  await page.evaluate(
    () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
  );
  await page.screenshot({ path: out });
} finally {
  await browser.close();
}
