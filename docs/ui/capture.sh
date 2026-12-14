#!/usr/bin/env bash
# Capture the host UI review matrix with deterministic demo data.
# Requires: pnpm, chromium, curl. Run from anywhere in the repo.
#
# Two captures of one commit must produce byte-identical files, so
# scripts/pixel-diff.sh can compare product CSS. The capture therefore:
#   - injects a capture stylesheet that stops the text caret and every
#     animation and transition, including portal nodes below <body>, which the
#     `.app--static` utility cannot reach (MSW-256);
#   - waits for the fonts, two animation frames, and then two consecutive
#     screenshots that are byte-identical before it writes the file.
# The product CSS stays untouched; only this run sees the injected rules.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [ -d "$HOME/.npm-global/bin" ]; then
  export PATH="$HOME/.npm-global/bin:$PATH"
fi

CHROMIUM="${CHROMIUM:-chromium}"
PORT="${PORT:-4173}"
OUT="docs/ui/screens"
mkdir -p "$OUT"

VITE_DEMO=1 pnpm --dir ui build >/dev/null
if curl -s -o /dev/null "http://localhost:$PORT/"; then
  echo "Port $PORT is already in use. Stop that server first." >&2
  exit 1
fi

# --bypass-lock: a preview left by a crashed run keeps Vite's per-project
# command lock and makes the next capture die with "found another preview".
# The port check above is the real guard; the lock only adds a second failure.
( cd ui && exec ./node_modules/.bin/vite preview --port "$PORT" --strictPort --bypass-lock ) >"${TMPDIR:-/tmp}/monsquaz-ui-preview.log" 2>&1 &
PREVIEW_PID=$!
trap 'kill "$PREVIEW_PID" 2>/dev/null || true' EXIT

for _ in $(seq 1 40); do
  if curl -s -o /dev/null "http://localhost:$PORT/"; then
    break
  fi
  sleep 0.25
done

BUILT_JS="$(grep -o 'index-[A-Za-z0-9_-]*\.js' ui/dist/index.html | head -1)"
SERVED_HTML="$(curl -s "http://localhost:$PORT/")"
if [[ "$SERVED_HTML" != *"$BUILT_JS"* ]]; then
  echo "Preview server is not serving this checkout's build." >&2
  exit 1
fi

PROFILE="$(mktemp -d)"
trap 'kill "$PREVIEW_PID" 2>/dev/null || true; rm -rf "$PROFILE"' EXIT

WORK="$PWD/target/capture"
JOBS="$WORK/jobs.tsv"
mkdir -p "$WORK"
: > "$JOBS"

# The shot driver runs every state in one browser. Playwright reaches the
# fonts, the frames, and the portal nodes; plain `chromium --screenshot` fires
# on its own schedule and cannot inject the capture stylesheet.
cat > "$WORK/shot.mjs" <<'NODE'
// Driver for docs/ui/capture.sh. One browser for every shot.
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(process.env.UI_DIR + "/");
const { chromium } = require("@playwright/test");

// `caret-color` stops the blinking text caret, which differs between two runs
// of the same commit. `animation` and `transition` stop the portal spinner and
// every other moving part. Both are `!important` and unscoped, so they reach
// dialogs portaled below <body>. The product CSS is unchanged.
const CAPTURE_CSS = `
*, *::before, *::after {
  animation: none !important;
  transition: none !important;
  caret-color: transparent !important;
}`;

// Install the sheet before the first script runs. A dialog that starts a spin
// or an entrance animation before the sheet arrives keeps a raster of a
// fractional frame, and that raster differs between runs (MSW-256).
const INSTALL_CSS = `(() => {
  const css = ${JSON.stringify(CAPTURE_CSS)};
  const apply = () => {
    if (document.getElementById("capture-style")) return;
    const style = document.createElement("style");
    style.id = "capture-style";
    style.textContent = css;
    const parent = document.head || document.documentElement;
    if (parent) parent.appendChild(style);
  };
  apply();
  if (!document.getElementById("capture-style")) {
    document.addEventListener("DOMContentLoaded", apply, { once: true });
  }
})();`;

// A page that never settles is a harness bug, not a slow build.
const SETTLE_ATTEMPTS = 20;
const SETTLE_PAUSE_MS = 60;

const [jobsPath, outDir] = process.argv.slice(2);

const twoFrames = (page) =>
  page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );

// Screenshot until two consecutive frames are identical, then keep that frame.
// A fixed sleep would guess; this proves the page stopped moving.
async function settle(page, name) {
  let previous = null;
  for (let attempt = 0; attempt < SETTLE_ATTEMPTS; attempt += 1) {
    const png = await page.screenshot({ animations: "disabled", caret: "hide" });
    if (previous && previous.equals(png)) {
      return png;
    }
    previous = png;
    await page.waitForTimeout(SETTLE_PAUSE_MS);
  }
  throw new Error(`capture ${name} did not settle: consecutive frames differ`);
}

async function capture(browser, job) {
  const context = await browser.newContext({
    viewport: { width: job.width, height: job.height },
    deviceScaleFactor: 1,
    colorScheme: job.theme,
  });
  try {
    const page = await context.newPage();
    await context.addInitScript({ content: INSTALL_CSS });
    await page.goto(job.url, { waitUntil: "domcontentloaded", timeout: 15000 });
    const installed = await page.evaluate(
      () => !!document.getElementById("capture-style"),
    );
    if (!installed) {
      throw new Error(`capture ${job.name} did not install the capture sheet`);
    }
    // A demo page paints a static skeleton before its sample data arrives, and
    // two identical frames of that skeleton look settled. Wait for the
    // view-level skeleton to clear; `state=loading` asks for it on purpose.
    if (!job.url.includes("state=loading")) {
      await page
        .waitForFunction(
          () => !document.querySelector('.view[aria-busy="true"]'),
          undefined,
          { timeout: 15000 },
        )
        .catch(() => {
          throw new Error(`capture ${job.name} stayed on its loading skeleton`);
        });
    }
    await page.evaluate(() => document.fonts.ready);
    for (const [kind, first, second] of JSON.parse(job.actions || "[]")) {
      if (kind === "click") {
        await page.getByRole("button", { name: first }).click();
      } else if (kind === "text") {
        await page.getByText(first, { exact: true }).click();
      } else if (kind === "fill") {
        await page.getByLabel(first).fill(second);
      }
    }
    if (job.scroll === "bottom") {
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
    }
    // Two frames: a popup or a menu places itself again after the layout settles.
    await twoFrames(page);
    const out = join(outDir, `${job.name}.png`);
    await writeFile(out, await settle(page, job.name));
    console.log(`wrote ${out}`);
  } finally {
    await context.close();
  }
}

async function main() {
  const jobs = (await readFile(jobsPath, "utf8"))
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [name, url, width, height, scroll, actions, theme] = line.split("\t");
      return {
        name,
        url,
        width: Number(width),
        height: Number(height),
        scroll,
        actions,
        theme,
      };
    });
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM_PATH || undefined,
    args: [
      "--no-sandbox",
      "--disable-gpu",
      "--hide-scrollbars",
      "--force-device-scale-factor=1",
      // One level of anti-aliasing jitter remains on thin light text and on
      // rounded corners: LCD text re-rasterizes slightly differently when the
      // layer behind it changes. Grayscale glyphs with one glyph position are
      // stable across runs (MSW-256).
      "--disable-lcd-text",
      "--disable-font-subpixel-positioning",
    ],
  });
  try {
    for (const job of jobs) {
      await capture(browser, job);
    }
  } finally {
    await browser.close();
  }
  console.log(`captured ${jobs.length} screenshots`);
}

main().catch((error) => {
  console.error(error.message ?? error);
  process.exit(1);
});
NODE

# A state with a positioned popup open on load: Playwright waits for the
# layout to settle, so the popup sits where a person sees it.
pwshot() {
  local name="$1"
  local query="$2"
  local width="$3"
  local height="$4"
  local scroll="${5:-}"
  local actions="${6:-}"
  if [ -n "${ONLY:-}" ] && [[ "$name" != *"$ONLY"* ]]; then
    return
  fi
  job "$name" "$query" "$width" "$height" "$scroll" "$actions"
}

shot() {
  local name="$1"
  local query="$2"
  local width="$3"
  local height="$4"
  if [ -n "${ONLY:-}" ] && [[ "$name" != *"$ONLY"* ]]; then
    return
  fi
  job "$name" "$query" "$width" "$height"
}

# Record one capture. The driver captures every record after the matrix is
# complete: one browser, one pass.
job() {
  local name="$1"
  local query="$2"
  local width="$3"
  local height="$4"
  local scroll="${5:-}"
  local actions="${6:-}"
  local theme=dark
  if [[ "$name" == *-light-* ]]; then
    theme=light
  fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$name" \
    "http://localhost:$PORT/?demo=1&static=1&theme=$theme&$query" \
    "$width" "$height" "$scroll" "$actions" "$theme" >>"$JOBS"
}

shot mission-first-run-dark-1280 "view=mission&state=empty&readiness=blocked" 1280 800
shot mission-first-run-channels-dark-1280 "view=mission&state=empty&readiness=channels" 1280 800
shot mission-first-run-channels-dark-640 "view=mission&state=empty&readiness=channels" 640 900
shot mission-first-run-channels-light-1280 "view=mission&state=empty&readiness=channels" 1280 800
shot mission-first-run-channels-light-640 "view=mission&state=empty&readiness=channels" 640 900
shot mission-loading-dark-1280 "view=mission&state=loading" 1280 800
shot mission-populated-dark-1280 "view=mission" 1280 800
shot mission-error-dark-1280 "view=mission&state=error" 1280 800
shot mission-long-dark-1280 "view=mission&state=long" 1280 800
shot mission-bot-offline-dark-1280 "view=mission&state=offline" 1280 800
shot mission-populated-light-1280 "view=mission&theme=light" 1280 800
shot mission-populated-dark-1024 "view=mission" 1024 700
shot mission-first-run-dark-1024 "view=mission&state=empty&readiness=blocked" 1024 700
shot mission-first-run-light-1280 "view=mission&state=empty&readiness=blocked&theme=light" 1280 800
shot mission-first-run-light-1024 "view=mission&state=empty&readiness=blocked&theme=light" 1024 700
shot mission-first-run-dark-640 "view=mission&state=empty&readiness=blocked" 640 400
shot mission-first-run-light-640 "view=mission&state=empty&readiness=blocked&theme=light" 640 400
shot mission-loading-dark-1024 "view=mission&state=loading" 1024 700
shot mission-error-dark-1024 "view=mission&state=error" 1024 700
shot mission-long-dark-1024 "view=mission&state=long" 1024 700
shot mission-dense-dark-1024 "view=mission&state=dense" 1024 700
shot mission-populated-light-1024 "view=mission&theme=light" 1024 700
shot mission-populated-dark-zoom200 "view=mission" 640 400
pwshot mission-split-dark-1280 "view=mission&split=1" 1280 800
pwshot mission-split-light-1280 "view=mission&split=1&theme=light" 1280 800
pwshot mission-split-dark-640 "view=mission&split=1" 640 900
shot handover-dark-1280 "view=mission&dialog=handover" 1280 800
shot handover-dark-1024 "view=mission&dialog=handover" 1024 700
shot handover-light-1280 "view=mission&dialog=handover&theme=light" 1280 800
# D-124: Hide names masks the facts, the decisions, and the pack review.
shot mission-hide-names-dark-1280 "view=mission&state=default&packReview=1&hideNames=1" 1280 800
shot mission-hide-names-light-1280 "view=mission&state=default&packReview=1&hideNames=1&theme=light" 1280 800
# D-124: Reopen is a secondary action and asks before it voids the draft plan.
shot mission-schedule-review-dark-1280 "view=mission&state=not-started" 1280 800
shot mission-schedule-review-light-1280 "view=mission&state=not-started&theme=light" 1280 800
shot mission-reopen-dark-1280 "view=mission&state=not-started&dialog=reopen" 1280 800
shot mission-reopen-light-1280 "view=mission&state=not-started&dialog=reopen&theme=light" 1280 800
# D-123: the A/B compare player, and the Host files card under the activity.
shot compare-dark-1280 "view=mission&dialog=compare" 1280 800
shot compare-light-1280 "view=mission&dialog=compare&theme=light" 1280 800
shot compare-dark-640 "view=mission&dialog=compare" 640 900
shot compare-empty-dark-1024 "view=mission&state=join-phase&dialog=compare" 1024 700
pwshot compare-reveal-dark-1280 "view=reveal" 1280 800 "" '[["click","Compare before/after, v2"]]'
pwshot mission-host-files-dark-1280 "view=mission" 1280 800 bottom
pwshot mission-host-files-light-1280 "view=mission&theme=light" 1280 800 bottom
# D-124: a queue host can download the runbook without a schedule.
pwshot mission-queue-host-files-dark-1280 "view=mission&state=queue" 1280 1000 bottom
pwshot mission-queue-host-files-light-1280 "view=mission&state=queue&theme=light" 1280 1000 bottom
pwshot mission-queue-host-files-dark-1024 "view=mission&state=queue" 1024 900 bottom
shot mission-fill-in-dark-1280 "view=mission&dialog=fillin" 1280 800
shot mission-missed-dark-1280 "view=mission&dialog=missed" 1280 800
shot mission-fill-in-dark-1024 "view=mission&dialog=fillin" 1024 700
shot mission-fill-in-light-1280 "view=mission&dialog=fillin&theme=light" 1280 800
shot mission-fill-in-light-1024 "view=mission&dialog=fillin&theme=light" 1024 700
shot mission-fill-in-list-dark-1280 "view=mission&dialog=fillin&fillinFlow=host_list" 1280 800
shot mission-fill-in-list-dark-1024 "view=mission&dialog=fillin&fillinFlow=host_list" 1024 700
shot mission-fill-in-list-light-1280 "view=mission&dialog=fillin&fillinFlow=host_list&theme=light" 1280 800
shot mission-fill-in-list-light-1024 "view=mission&dialog=fillin&fillinFlow=host_list&theme=light" 1024 700
shot mission-fill-in-chain-dark-1280 "view=mission&dialog=fillin&fillinFlow=auto_chain" 1280 800
shot mission-fill-in-empty-dark-1280 "view=mission&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1" 1280 800
shot mission-fill-in-empty-dark-1024 "view=mission&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1" 1024 700
shot mission-fill-in-empty-light-1280 "view=mission&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1&theme=light" 1280 800
shot mission-fill-in-empty-light-1024 "view=mission&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1&theme=light" 1024 700
shot mission-fill-in-error-dark-1280 "view=mission&dialog=fillin&fillinError=1" 1280 800
shot plan-fill-in-dark-1280 "view=plan&state=stranded&dialog=fillin" 1280 800
shot plan-fill-in-dark-1024 "view=plan&state=stranded&dialog=fillin" 1024 700
shot plan-fill-in-light-1280 "view=plan&state=stranded&dialog=fillin&theme=light" 1280 800
shot plan-fill-in-light-1024 "view=plan&state=stranded&dialog=fillin&theme=light" 1024 700
shot plan-stranded-dark-1280 "view=plan&state=stranded" 1280 800
shot plan-stranded-dark-1024 "view=plan&state=stranded" 1024 700
shot plan-stranded-light-1280 "view=plan&state=stranded&theme=light" 1280 800
shot plan-stranded-light-1024 "view=plan&state=stranded&theme=light" 1024 700
pwshot people-add-file-dark-1280 "view=people&menu=first&turn=holding" 1280 800
pwshot settings-bot-wait-dark-1280 "view=settings&dialog=bot&state=empty&botError=wait" 1280 900
pwshot settings-bot-wait-light-1280 "view=settings&dialog=bot&state=empty&botError=wait&theme=light" 1280 900
pwshot settings-bot-joined-dark-1280 "view=settings&dialog=bot&state=empty&botError=joined" 1280 900
pwshot settings-bot-joined-light-1280 "view=settings&dialog=bot&state=empty&botError=joined&theme=light" 1280 900

shot mission-expiry-dark-640 "view=mission&state=expiry" 640 800
shot mission-expiry-light-640 "view=mission&state=expiry" 640 800
shot people-populated-dark-640 "view=people" 640 900
shot people-dense-dark-640 "view=people&state=dense" 640 1200
shot people-delivery-risk-dark-1280 "view=people&risk=1" 1280 800
shot people-delivery-risk-light-1280 "view=people&risk=1&theme=light" 1280 800
pwshot people-menu-dark-1280 "view=people&state=not-started&menu=first" 1280 800
pwshot people-menu-dark-1024 "view=people&state=not-started&menu=first" 1024 700
pwshot people-menu-dark-640 "view=people&state=not-started&menu=first" 640 900
shot people-claim-dark-1280 "view=people&dialog=claim" 1280 800
shot people-claim-dark-1024 "view=people&dialog=claim" 1024 700
shot people-claim-dark-640 "view=people&dialog=claim" 640 900
pwshot people-menu-light-1280 "view=people&state=not-started&menu=first&theme=light" 1280 800
pwshot people-menu-light-1024 "view=people&state=not-started&menu=first&theme=light" 1024 700
pwshot people-menu-light-640 "view=people&state=not-started&menu=first&theme=light" 640 900
shot setup-populated-dark-640 "view=setup" 640 900
shot setup-populated-light-1024 "view=setup" 1024 700
shot setup-populated-light-640 "view=setup" 640 900
shot setup-unlocked-dark-1280 "view=setup&state=seed-setup" 1280 800
shot setup-unlocked-dark-1024 "view=setup&state=seed-setup" 1024 700
shot setup-unlocked-dark-640 "view=setup&state=seed-setup" 640 900
shot setup-unlocked-light-1280 "view=setup&state=seed-setup" 1280 800
shot setup-unlocked-light-1024 "view=setup&state=seed-setup" 1024 700
shot setup-unlocked-light-640 "view=setup&state=seed-setup" 640 900
shot setup-refused-dark-1280 "view=setup&state=seed-setup&setupProblem=1" 1280 800
shot setup-refused-dark-1024 "view=setup&state=seed-setup&setupProblem=1" 1024 700
shot setup-refused-dark-640 "view=setup&state=seed-setup&setupProblem=1" 640 1400
shot setup-refused-light-1280 "view=setup&state=seed-setup&setupProblem=1" 1280 800
shot setup-refused-light-1024 "view=setup&state=seed-setup&setupProblem=1" 1024 700
shot setup-refused-light-640 "view=setup&state=seed-setup&setupProblem=1" 640 1400
shot setup-revealed-dark-1280 "view=setup&state=published" 1280 800
# The locked plan, before the reveal: the round length stays editable, and
# every other setting is read-only.
shot setup-locked-dark-1280 "view=setup" 1280 800
shot setup-locked-light-1280 "view=setup&theme=light" 1280 800
shot setup-locked-dark-1024 "view=setup" 1024 700
shot setup-locked-dark-640 "view=setup" 640 900
shot setup-review-light-1280 "view=setup&state=seed-setup&step=review" 1280 800
shot setup-review-dark-640 "view=setup&state=seed-setup&step=review" 640 900
shot mission-seed-past-dark-1280 "view=mission&state=seed-setup&seedPast=1" 1280 800
shot mission-seed-past-light-1280 "view=mission&state=seed-setup&seedPast=1" 1280 800
shot mission-seed-past-dark-640 "view=mission&state=seed-setup&seedPast=1" 640 900
shot setup-queue-basics-dark-640 "view=setup&state=seed-setup&mode=Queue" 640 900
shot plan-dense-dark-640 "view=plan&state=dense" 640 900
shot plan-populated-dark-640 "view=plan" 640 900
shot shell-command-palette-dark-1280 "view=mission&palette=1" 1280 800
shot shell-command-palette-first-run-dark-1280 "view=mission&state=empty&readiness=blocked&palette=1" 1280 800
shot shell-command-palette-first-run-dark-1024 "view=mission&state=empty&readiness=blocked&palette=1" 1024 700
shot shell-command-palette-first-run-dark-640 "view=mission&state=empty&readiness=blocked&palette=1" 640 400
shot shell-command-palette-first-run-light-1280 "view=mission&state=empty&readiness=blocked&palette=1&theme=light" 1280 800
shot shell-command-palette-first-run-light-1024 "view=mission&state=empty&readiness=blocked&palette=1&theme=light" 1024 700
shot shell-command-palette-first-run-light-640 "view=mission&state=empty&readiness=blocked&palette=1&theme=light" 640 400

pwshot setup-bottom-dark-1280 "view=setup" 1280 800 bottom
pwshot setup-bottom-dark-1024 "view=setup" 1024 700 bottom
pwshot setup-bottom-dark-640 "view=setup" 640 400 bottom
pwshot setup-bottom-light-1280 "view=setup&theme=light" 1280 800 bottom
pwshot setup-bottom-light-1024 "view=setup&theme=light" 1024 700 bottom
pwshot setup-bottom-light-640 "view=setup&theme=light" 640 400 bottom
pwshot setup-toast-dark-1280 "view=setup&notice=Settings%20saved." 1280 800
pwshot setup-toast-dark-640 "view=setup&notice=Settings%20saved." 640 400
shot setup-first-run-dark-1280 "view=setup&state=empty" 1280 800
shot setup-new-light-1280 "view=setup&state=empty" 1280 800
shot setup-new-dark-1024 "view=setup&state=empty" 1024 700
shot setup-new-light-1024 "view=setup&state=empty" 1024 700
shot setup-new-dark-640 "view=setup&state=empty" 640 400
shot setup-new-light-640 "view=setup&state=empty" 640 400
pwshot setup-new-custom-dark-1280 "view=setup&state=empty" 1280 800 "" '[["text","Advanced"],["fill","Maximum rounds (optional)","3"]]'
pwshot setup-new-custom-light-1280 "view=setup&state=empty" 1280 800 "" '[["text","Advanced"],["fill","Maximum rounds (optional)","3"]]'
pwshot setup-new-advanced-dark-1280 "view=setup&state=empty" 1280 800 "" '[["text","Advanced"]]'
pwshot setup-new-advanced-light-1280 "view=setup&state=empty" 1280 800 "" '[["text","Advanced"]]'
pwshot setup-new-review-dark-1280 "view=setup&state=empty" 1280 800 "" '[["fill","Event name","Winter Swap"],["click","Review settings"]]'
pwshot setup-new-review-light-1280 "view=setup&state=empty" 1280 800 "" '[["fill","Event name","Winter Swap"],["click","Review settings"]]'
pwshot setup-new-review-dark-1024 "view=setup&state=empty" 1024 700 "" '[["fill","Event name","Winter Swap"],["click","Review settings"]]'
pwshot setup-new-blocked-dark-1280 "view=setup&state=empty&setupProblem=1" 1280 800 "" '[["fill","Event name","Winter Swap"]]'
pwshot setup-new-blocked-light-1280 "view=setup&state=empty&setupProblem=1" 1280 800 "" '[["fill","Event name","Winter Swap"]]'
shot setup-loading-dark-1280 "view=setup&state=loading" 1280 800
shot setup-populated-dark-1280 "view=setup" 1280 800
shot setup-error-dark-1280 "view=setup&state=error" 1280 800
shot setup-long-dark-1280 "view=setup&state=long" 1280 800
shot setup-populated-light-1280 "view=setup&theme=light" 1280 800
shot setup-populated-dark-1024 "view=setup" 1024 700
shot setup-populated-dark-1280x1200 "view=setup" 1280 1200
shot setup-populated-dark-1024x1100 "view=setup" 1024 1100
shot setup-review-dark-1280 "view=setup&state=seed-setup&step=review" 1280 800
shot setup-review-blocked-dark-1280 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 1280 1400
shot setup-review-blocked-dark-1024 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 1024 1200
shot setup-review-blocked-dark-640 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 640 1400
shot setup-review-blocked-light-1280 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 1280 1400
shot setup-review-blocked-light-1024 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 1024 1200
shot setup-review-blocked-light-640 "view=setup&step=review&state=seed-setup&readiness=blocked&pack=uploaded" 640 1400
shot setup-review-ready-dark-1280 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 1280 1400
shot setup-review-ready-dark-1024 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 1024 1200
shot setup-review-ready-dark-640 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 640 1400
shot setup-review-ready-light-1280 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 1280 1400
shot setup-review-ready-light-1024 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 1024 1200
shot setup-review-ready-light-640 "view=setup&step=review&state=seed-setup&readiness=ready&pack=uploaded" 640 1400
shot setup-review-pack-info-dark-1280 "view=setup&step=review&state=seed-setup&readiness=ready" 1280 1400
shot setup-review-pack-info-light-1280 "view=setup&step=review&state=seed-setup&readiness=ready" 1280 1400
shot setup-queue-review-dark-1280 "view=setup&state=seed-setup&mode=Queue&step=review" 1280 800
shot setup-queue-review-dark-1024 "view=setup&state=seed-setup&mode=Queue&step=review" 1024 700
shot setup-queue-review-light-1280 "view=setup&state=seed-setup&mode=Queue&step=review&theme=light" 1280 800
shot setup-queue-basics-dark-1280 "view=setup&state=seed-setup&mode=Queue&focus=queue-settings" 1280 800
shot setup-queue-basics-dark-1024 "view=setup&state=seed-setup&mode=Queue&focus=queue-settings" 1024 700
shot setup-queue-basics-light-1280 "view=setup&state=seed-setup&mode=Queue&focus=queue-settings" 1280 800
# D-125: the open schedule works in queue mode and shows who edited what so far.
shot setup-queue-open-schedule-dark-1280 "view=setup&state=seed-setup&mode=Queue&visibility=Open&advanced=1&focus=visibility" 1280 800
shot setup-queue-open-schedule-light-1280 "view=setup&state=seed-setup&mode=Queue&visibility=Open&advanced=1&focus=visibility&theme=light" 1280 800
shot setup-queue-validation-dark-1280 "view=setup&state=seed-setup&mode=Queue&queueInvalid=1&focus=queue-settings" 1280 800
shot setup-queue-validation-dark-1024 "view=setup&state=seed-setup&mode=Queue&queueInvalid=1&focus=queue-settings" 1024 700
shot setup-queue-validation-light-1280 "view=setup&state=seed-setup&mode=Queue&queueInvalid=1&focus=queue-settings" 1280 800
shot setup-review-dark-1024 "view=setup&state=seed-setup&step=review" 1024 700
shot setup-review-light-1280 "view=setup&state=seed-setup&step=review&theme=light" 1280 800
shot setup-review-dark-1280x1400 "view=setup&state=seed-setup&step=review" 1280 1400
shot setup-review-dark-1024x1000 "view=setup&state=seed-setup&step=review" 1024 1000
shot setup-review-dark-1024x1100 "view=setup&state=seed-setup&step=review" 1024 1100
shot setup-review-light-1280x1400 "view=setup&state=seed-setup&step=review&theme=light" 1280 1400
shot mission-join-dark-1280 "view=mission&state=join-phase" 1280 800
shot mission-join-dark-1024 "view=mission&state=join-phase" 1024 700
shot mission-join-light-1280 "view=mission&state=join-phase&theme=light" 1280 800
shot mission-join-light-1024 "view=mission&state=join-phase&theme=light" 1024 700
shot mission-join-dark-zoom200 "view=mission&state=join-phase" 640 400
shot mission-join-light-zoom200 "view=mission&state=join-phase&theme=light" 640 400
shot mission-join-long-zone-dark-1280 "view=mission&state=join-phase&joinTimezone=America/Argentina/ComodRivadavia" 1280 800
shot mission-join-late-dark-1280 "view=mission&state=join-late" 1280 800
shot mission-join-late-dark-1024 "view=mission&state=join-late" 1024 700
shot mission-join-late-dark-640 "view=mission&state=join-late" 640 900
shot mission-join-late-light-1280 "view=mission&state=join-late&theme=light" 1280 800
shot mission-join-late-light-1024 "view=mission&state=join-late&theme=light" 1024 700
shot mission-join-late-light-640 "view=mission&state=join-late&theme=light" 640 900
shot mission-join-late-dark-zoom200 "view=mission&state=join-late" 640 400
shot mission-join-late-light-zoom200 "view=mission&state=join-late&theme=light" 640 400
# MSW-230: each card follows the phase. Explicit names: check-screenshots reads them.
shot mission-join-empty-dark-1280 "view=mission&state=join-empty" 1280 800
shot mission-join-empty-dark-1024 "view=mission&state=join-empty" 1024 700
shot mission-join-empty-dark-640 "view=mission&state=join-empty" 640 900
shot mission-join-empty-light-1280 "view=mission&state=join-empty&theme=light" 1280 800
shot mission-join-empty-light-1024 "view=mission&state=join-empty&theme=light" 1024 700
shot mission-join-empty-light-640 "view=mission&state=join-empty&theme=light" 640 900
shot mission-join-seeded-dark-1280 "view=mission&state=join-seeded" 1280 800
shot mission-join-seeded-dark-1024 "view=mission&state=join-seeded" 1024 700
shot mission-join-seeded-dark-640 "view=mission&state=join-seeded" 640 900
shot mission-join-seeded-light-1280 "view=mission&state=join-seeded&theme=light" 1280 800
shot mission-join-seeded-light-1024 "view=mission&state=join-seeded&theme=light" 1024 700
shot mission-join-seeded-light-640 "view=mission&state=join-seeded&theme=light" 640 900
shot mission-join-seeded-dark-zoom200 "view=mission&state=join-seeded" 640 400
shot mission-join-seeded-light-zoom200 "view=mission&state=join-seeded&theme=light" 640 400
shot mission-join-closed-dark-1280 "view=mission&state=join-closed" 1280 800
shot mission-join-closed-dark-1024 "view=mission&state=join-closed" 1024 700
shot mission-join-closed-dark-640 "view=mission&state=join-closed" 640 900
shot mission-join-closed-light-1280 "view=mission&state=join-closed&theme=light" 1280 800
shot mission-join-closed-light-1024 "view=mission&state=join-closed&theme=light" 1024 700
shot mission-join-closed-light-640 "view=mission&state=join-closed&theme=light" 640 900
shot mission-join-closed-dark-zoom200 "view=mission&state=join-closed" 640 400
shot mission-join-closed-light-zoom200 "view=mission&state=join-closed&theme=light" 640 400
shot mission-join-offline-dark-1280 "view=mission&state=join-offline" 1280 800
shot mission-join-offline-dark-1024 "view=mission&state=join-offline" 1024 700
shot mission-join-offline-dark-640 "view=mission&state=join-offline" 640 900
shot mission-join-offline-light-1280 "view=mission&state=join-offline&theme=light" 1280 800
shot mission-join-offline-light-1024 "view=mission&state=join-offline&theme=light" 1024 700
shot mission-join-offline-light-640 "view=mission&state=join-offline&theme=light" 640 900
shot mission-join-offline-dark-zoom200 "view=mission&state=join-offline" 640 400
shot mission-join-offline-light-zoom200 "view=mission&state=join-offline&theme=light" 640 400
shot mission-fill-in-assigned-dark-1280 "view=mission&state=fill-in-assigned" 1280 800
shot mission-fill-in-assigned-dark-1024 "view=mission&state=fill-in-assigned" 1024 700
shot mission-fill-in-assigned-dark-640 "view=mission&state=fill-in-assigned" 640 900
shot mission-fill-in-assigned-light-1280 "view=mission&state=fill-in-assigned&theme=light" 1280 800
shot mission-fill-in-assigned-light-1024 "view=mission&state=fill-in-assigned&theme=light" 1024 700
shot mission-fill-in-assigned-light-640 "view=mission&state=fill-in-assigned&theme=light" 640 900
shot mission-seed-setup-dark-1280 "view=mission&state=seed-setup" 1280 800
shot mission-seed-setup-dark-1024 "view=mission&state=seed-setup" 1024 700
shot mission-seed-setup-light-1280 "view=mission&state=seed-setup&theme=light" 1280 800
shot mission-seed-setup-no-pack-dark-1280 "view=mission&state=seed-setup&packType=None" 1280 800
shot mission-seed-setup-no-pack-dark-1024 "view=mission&state=seed-setup&packType=None" 1024 700
shot mission-seed-setup-reference-dark-1280 "view=mission&state=seed-setup&packType=Reference%20track" 1280 800
shot mission-seed-setup-reference-light-1280 "view=mission&state=seed-setup&packType=Reference%20track&theme=light" 1280 800
shot mission-queue-dark-1280 "view=mission&state=queue" 1280 800
shot mission-queue-dark-1024 "view=mission&state=queue" 1024 700
shot mission-queue-light-1280 "view=mission&state=queue&theme=light" 1280 800
shot mission-queue-dark-zoom200 "view=mission&state=queue" 640 400
# D-125: Stop the queue names what stops, with the still-out count.
shot mission-queue-stop-dark-1280 "view=mission&state=queue&dialog=stop-queue" 1280 800
shot mission-queue-stop-light-1280 "view=mission&state=queue&dialog=stop-queue&theme=light" 1280 800
# D-125/D-126: the pack review ask names a real control after the start, and
# the stopped queue keeps the title deadline on screen.
shot mission-queue-pack-closed-dark-1280 "view=mission&state=queue&packReview=1" 1280 800
shot mission-queue-stopped-dark-1280 "view=mission&state=queue&queueStopped=1" 1280 800
shot mission-queue-stopped-light-1280 "view=mission&state=queue&queueStopped=1&theme=light" 1280 800
# D-126: after the 24 h title window the host may publish.
shot mission-queue-title-ended-dark-1280 "view=mission&state=queue&queueStopped=1&titleWindow=passed" 1280 800
# R7 host: the Queue page is a real page, running and stopped.
shot queue-page-dark-1280 "view=plan&state=queue" 1280 800
shot queue-page-light-1280 "view=plan&state=queue&theme=light" 1280 800
shot queue-page-stopped-dark-1280 "view=plan&state=queue&queueStopped=1" 1280 800
# D-127: a stopped queue that is paused keeps Stop on the banner and the
# title window on hold.
shot mission-queue-paused-dark-1280 "view=mission&state=queue&paused=1" 1280 800
shot queue-page-stopped-paused-dark-1280 "view=plan&state=queue&queueStopped=1&queuePaused=1" 1280 800
shot mission-paused-dark-1280 "view=mission&paused=1" 1280 800
shot mission-paused-dark-1024 "view=mission&paused=1" 1024 700
shot mission-paused-light-1280 "view=mission&paused=1&theme=light" 1280 800
shot mission-pack-review-dark-1280 "view=mission&state=quiet&packReview=1" 1280 800
shot mission-pack-review-dark-1024 "view=mission&state=quiet&packReview=1" 1024 700
shot mission-pack-review-light-1280 "view=mission&state=quiet&packReview=1&theme=light" 1280 800
shot mission-left-hole-dark-1280 "view=mission&state=quiet&leftHole=1" 1280 800
shot mission-expiry-dark-1280 "view=mission&state=expiry" 1280 800
shot mission-expiry-dark-1024 "view=mission&state=expiry" 1024 700
shot mission-expiry-light-1280 "view=mission&state=expiry&theme=light" 1280 800
shot mission-outage-dark-1280 "view=mission&state=outage" 1280 800
shot mission-outage-dark-1024 "view=mission&state=outage" 1024 700
shot mission-outage-light-1280 "view=mission&state=outage&theme=light" 1280 800
shot mission-outage-light-1024 "view=mission&state=outage&theme=light" 1024 700
shot mission-outage-dark-640 "view=mission&state=outage" 640 900
shot mission-outage-light-640 "view=mission&state=outage&theme=light" 640 900
shot mission-outage-dark-zoom200 "view=mission&state=outage" 640 400
shot mission-outage-light-zoom200 "view=mission&state=outage&theme=light" 640 400
shot mission-seed-error-dark-1280 "view=mission&state=seed-setup&seedError=1" 1280 800

# MSW-275: a 66-character event name at the app's minimum window, 768, and 360.
shot mission-header-long-dark-1024 "view=mission&state=long" 1024 820
shot mission-header-long-dark-768 "view=mission&state=long" 768 900
shot mission-header-long-dark-360 "view=mission&state=long" 360 800

shot people-empty-dark-1280 "view=people&state=empty" 1280 800
shot people-loading-dark-1280 "view=people&state=loading" 1280 800
shot people-populated-dark-1280 "view=people" 1280 800
shot people-error-dark-1280 "view=people&state=error" 1280 800
shot people-long-dark-1280 "view=people&state=long" 1280 800
shot people-dense-dark-1280 "view=people&state=dense" 1280 800
shot people-populated-light-1280 "view=people&theme=light" 1280 800
shot people-away-dialog-dark-1280 "view=people&state=join-phase&dialog=away" 1280 800
shot people-away-dialog-dark-1024 "view=people&state=join-phase&dialog=away" 1024 700
# R7 host: the queue banner names the history, and a paused due time waits.
shot people-queue-open-schedule-dark-1280 "view=people&state=queue&openSchedule=1" 1280 800
shot people-queue-open-schedule-light-1280 "view=people&state=queue&openSchedule=1&theme=light" 1280 800
shot people-paused-due-dark-1280 "view=people&state=default&paused=1&turn=holding" 1280 800
# D-125: after the lock, the menu points away dates at Pause offers.
pwshot people-away-closed-menu-dark-1280 "view=people&menu=first" 1280 800
pwshot people-away-closed-menu-light-1280 "view=people&menu=first&theme=light" 1280 800
shot people-leave-dialog-dark-1280 "view=people&dialog=leave" 1280 800
shot people-leave-dialog-dark-1024 "view=people&dialog=leave" 1024 700
shot people-leave-dialog-light-1280 "view=people&dialog=leave&theme=light" 1280 800
shot people-leave-fill-in-dialog-dark-1280 "view=people&dialog=leave&person=fillin" 1280 800
shot people-leave-fill-in-dialog-dark-1024 "view=people&dialog=leave&person=fillin" 1024 700
shot people-leave-fill-in-dialog-light-1280 "view=people&dialog=leave&person=fillin&theme=light" 1280 800
shot people-restore-dialog-dark-1280 "view=people&dialog=restore" 1280 800
shot people-restore-dialog-dark-1024 "view=people&dialog=restore" 1024 700
shot people-restore-dialog-light-1280 "view=people&dialog=restore&theme=light" 1280 800
shot people-remove-dialog-dark-1280 "view=people&dialog=remove&person=284019376512385024" 1280 800
shot people-remove-dialog-dark-1024 "view=people&dialog=remove&person=284019376512385024" 1024 700
shot people-remove-dialog-light-1280 "view=people&dialog=remove&person=284019376512385024&theme=light" 1280 800
shot people-link-dialog-dark-1280 "view=people&dialog=link&person=284019376512385024" 1280 800
shot people-link-dialog-dark-1024 "view=people&dialog=link&person=284019376512385024" 1024 700
shot people-link-dialog-light-1280 "view=people&dialog=link&person=284019376512385024&theme=light" 1280 800
shot people-ban-dialog-dark-1280 "view=people&dialog=ban&person=284019376512385024" 1280 800
shot people-ban-dialog-dark-1024 "view=people&dialog=ban&person=284019376512385024" 1024 700
shot people-ban-dialog-light-1280 "view=people&dialog=ban&person=284019376512385024&theme=light" 1280 800
shot people-blocked-dark-1280 "view=people&blocks=1" 1280 800
shot people-blocked-light-1280 "view=people&blocks=1&theme=light" 1280 800
pwshot people-linked-menu-dark-1280 "view=people&linked=1&menu=first" 1280 800
pwshot people-linked-menu-light-1280 "view=people&linked=1&menu=first&theme=light" 1280 800
shot people-populated-dark-1024 "view=people" 1024 700
shot people-empty-dark-1024 "view=people&state=empty" 1024 700
shot people-loading-dark-1024 "view=people&state=loading" 1024 700
shot people-error-dark-1024 "view=people&state=error" 1024 700
shot people-long-dark-1024 "view=people&state=long" 1024 700
shot people-dense-dark-1024 "view=people&state=dense" 1024 700
shot people-populated-dark-zoom200 "view=people" 640 1600
shot people-holding-dark-1280 "view=people&turn=holding" 1280 800
shot people-nudge-dark-1280 "view=people&turn=holding&nudged=1" 1280 800
shot people-add-person-dark-1280 "view=people&dialog=add-person&person=1184276030002" 1280 800
shot people-add-person-refused-dark-1280 "view=people&state=not-started&dialog=add-person&person=1184276030002" 1280 800
shot people-expiry-dark-1280 "view=people&state=expiry" 1280 800
shot people-expiry-dark-1024 "view=people&state=expiry" 1024 700
shot people-expiry-light-1280 "view=people&state=expiry&theme=light" 1280 800

shot plan-empty-dark-1280 "view=plan&state=empty" 1280 800
shot plan-loading-dark-1280 "view=plan&state=loading" 1280 800
shot plan-populated-dark-1280 "view=plan" 1280 800
shot plan-error-dark-1280 "view=plan&state=error" 1280 800
shot plan-infeasible-dark-1280 "view=plan&state=infeasible" 1280 800
shot plan-infeasible-dark-1024 "view=plan&state=infeasible" 1024 700
shot plan-infeasible-dark-640 "view=plan&state=infeasible" 640 900
shot plan-flexible-dark-1280 "view=plan&state=flexible" 1280 800
shot plan-flexible-dark-1024 "view=plan&state=flexible" 1024 700
shot plan-long-dark-1280 "view=plan&state=long" 1280 800
shot plan-dense-dark-1280 "view=plan&state=dense" 1280 800
shot plan-edit-dark-1280 "view=plan&state=flexible&dialog=edit" 1280 800
shot plan-edit-selected-dark-1280 "view=plan&state=flexible&dialog=edit&candidate=first" 1280 800
shot plan-cell-focus-dark-1280 "view=plan&state=flexible&focus=cell" 1280 800
shot plan-edit-dark-1024 "view=plan&state=flexible&dialog=edit" 1024 700
shot plan-edit-light-1280 "view=plan&state=flexible&dialog=edit&theme=light" 1280 800
shot plan-edit-no-swap-dark-1280 "view=plan&state=flexible&dialog=edit&nocandidates=1" 1280 800
shot plan-edit-no-swap-dark-1024 "view=plan&state=flexible&dialog=edit&nocandidates=1" 1024 700
shot plan-edit-no-swap-light-1280 "view=plan&state=flexible&dialog=edit&nocandidates=1&theme=light" 1280 800
shot plan-edit-dark-zoom200 "view=plan&state=flexible&dialog=edit" 640 400
shot plan-populated-light-1280 "view=plan&theme=light" 1280 800
shot plan-populated-dark-1024 "view=plan" 1024 700
shot plan-populated-dark-640 "view=plan" 640 900
shot plan-populated-light-640 "view=plan&theme=light" 640 900
shot plan-empty-dark-1024 "view=plan&state=empty" 1024 700
shot plan-loading-dark-1024 "view=plan&state=loading" 1024 700
shot plan-error-dark-1024 "view=plan&state=error" 1024 700
shot plan-long-dark-1024 "view=plan&state=long" 1024 700
shot plan-dense-dark-1024 "view=plan&state=dense" 1024 700
shot plan-participant-view-dark-1280 "view=plan&participant=1" 1280 800
shot plan-full-dark-1280x2200 "view=plan" 1280 2200
shot plan-graph-dark-1280x1600 "view=plan" 1280 1600
shot plan-populated-dark-zoom200 "view=plan" 640 1600
shot plan-group-filter-dark-1280 "view=plan&group=A" 1280 800
shot plan-group-filter-dark-1024 "view=plan&group=A" 1024 700

shot settings-first-run-dark-1280 "view=settings&state=empty" 1280 800
shot settings-exports-blocked-dark-1280x2000 "view=settings&exports=blocked" 1280 2000
shot settings-exports-blocked-light-1280x2000 "view=settings&exports=blocked&theme=light" 1280 2000
shot settings-populated-dark-1280 "view=settings" 1280 800
shot settings-populated-light-1280 "view=settings&theme=light" 1280 800
shot settings-error-dark-1280 "view=settings&state=error" 1280 800
shot settings-long-dark-1280 "view=settings&state=long" 1280 800
shot settings-populated-dark-1024 "view=settings" 1024 700
shot settings-first-run-dark-1024 "view=settings&state=empty" 1024 700
shot settings-error-dark-1024 "view=settings&state=error" 1024 700
shot settings-long-dark-1024 "view=settings&state=long" 1024 700
shot settings-full-dark-1280x2000 "view=settings" 1280 2000
shot settings-blocks-dark-1280x2000 "view=settings&blocks=1" 1280 2000
shot settings-blocks-light-1280x2000 "view=settings&blocks=1" 1280 2000
shot settings-blocks-empty-dark-1280x2000 "view=settings" 1280 2000
shot settings-block-dialog-dark-1280 "view=settings&dialog=block" 1280 800
shot settings-block-dialog-dark-1024 "view=settings&dialog=block" 1024 700
shot settings-block-dialog-light-1280 "view=settings&dialog=block" 1280 800
shot settings-full-light-1280x2000 "view=settings&theme=light" 1280 2000
shot settings-bot-search-dark-1280 "view=settings&dialog=bot&botPicker=1" 1280 800
shot settings-bot-search-dark-1024 "view=settings&dialog=bot&botPicker=1" 1024 700
shot settings-bot-search-light-1280 "view=settings&dialog=bot&botPicker=1&theme=light" 1280 800
shot settings-block-search-dark-1280 "view=settings&dialog=block" 1280 800
shot settings-block-search-dark-1024 "view=settings&dialog=block" 1024 700
shot people-add-person-dark-1024 "view=people&dialog=add-person&person=1184276030002" 1024 700
shot people-add-person-light-1280 "view=people&dialog=add-person&person=1184276030002&theme=light" 1280 800
shot settings-bot-dialog-dark-1280 "view=settings&dialog=bot" 1280 800
shot settings-bot-dialog-light-1280 "view=settings&dialog=bot&theme=light" 1280 800
shot settings-bot-dialog-dark-1024 "view=settings&dialog=bot" 1024 700
shot settings-bot-dialog-dark-640 "view=settings&dialog=bot" 640 900
shot settings-bot-dialog-light-640 "view=settings&dialog=bot&theme=light" 640 900
shot settings-bot-dialog-dark-zoom200 "view=settings&dialog=bot" 640 400
shot settings-bot-dialog-light-zoom200 "view=settings&dialog=bot&theme=light" 640 400
shot settings-bot-token-replace-dark-1280 "view=settings&dialog=bot&botReplace=1" 1280 800
shot settings-bot-token-replace-light-1280 "view=settings&dialog=bot&botReplace=1&theme=light" 1280 800
shot settings-bot-token-replace-dark-1024 "view=settings&dialog=bot&botReplace=1" 1024 700
shot settings-bot-token-replace-light-1024 "view=settings&dialog=bot&botReplace=1&theme=light" 1024 700
shot settings-bot-token-replace-dark-640 "view=settings&dialog=bot&botReplace=1" 640 900
shot settings-bot-token-replace-light-640 "view=settings&dialog=bot&botReplace=1&theme=light" 640 900
shot settings-bot-token-replace-dark-zoom200 "view=settings&dialog=bot&botReplace=1" 640 400
shot settings-bot-token-replace-light-zoom200 "view=settings&dialog=bot&botReplace=1&theme=light" 640 400
shot settings-bot-map-dark-1280 "view=settings&dialog=bot&botMap=1" 1280 800
shot settings-bot-map-light-1280 "view=settings&dialog=bot&botMap=1&theme=light" 1280 800
shot settings-bot-map-dark-1024 "view=settings&dialog=bot&botMap=1" 1024 700
shot settings-bot-map-light-1024 "view=settings&dialog=bot&botMap=1&theme=light" 1024 700
shot settings-bot-map-dark-640 "view=settings&dialog=bot&botMap=1" 640 900
shot settings-bot-map-light-640 "view=settings&dialog=bot&botMap=1&theme=light" 640 900
shot settings-bot-one-channel-dark-1280 "view=settings&dialog=bot&botChannels=one" 1280 800
shot settings-bot-one-channel-light-1280 "view=settings&dialog=bot&botChannels=one&theme=light" 1280 800
shot settings-bot-one-channel-dark-1024 "view=settings&dialog=bot&botChannels=one" 1024 700
shot settings-bot-one-channel-light-1024 "view=settings&dialog=bot&botChannels=one&theme=light" 1024 700
shot settings-bot-one-channel-dark-640 "view=settings&dialog=bot&botChannels=one" 640 900
shot settings-bot-one-channel-light-640 "view=settings&dialog=bot&botChannels=one&theme=light" 640 900
shot settings-bot-dialog-empty-dark-1280 "view=settings&dialog=bot&state=empty" 1280 800
shot settings-bot-dialog-token-error-dark-1280 "view=settings&dialog=bot&botError=token" 1280 800
shot settings-bot-dialog-test-error-dark-1280 "view=settings&dialog=bot&botError=test" 1280 800
shot settings-bot-test-picker-dark-1280 "view=settings&dialog=bot&botPicker=1" 1280 800
shot settings-bot-test-picker-dark-1024 "view=settings&dialog=bot&botPicker=1" 1024 700
shot settings-bot-test-picker-dark-640 "view=settings&dialog=bot&botPicker=1" 640 900
shot settings-bot-test-picker-light-1280 "view=settings&dialog=bot&botPicker=1&theme=light" 1280 800
shot settings-bot-test-picker-light-1024 "view=settings&dialog=bot&botPicker=1&theme=light" 1024 700
shot settings-bot-test-picker-light-640 "view=settings&dialog=bot&botPicker=1&theme=light" 640 900
shot settings-bot-test-intent-off-dark-1280 "view=settings&dialog=bot" 1280 800
shot settings-bot-test-intent-off-dark-1024 "view=settings&dialog=bot" 1024 700
shot settings-bot-test-intent-off-dark-640 "view=settings&dialog=bot" 640 900
shot settings-bot-test-intent-off-light-1280 "view=settings&dialog=bot&theme=light" 1280 800
shot settings-bot-test-intent-off-light-1024 "view=settings&dialog=bot&theme=light" 1024 700
shot settings-bot-test-intent-off-light-640 "view=settings&dialog=bot&theme=light" 640 900
shot settings-bot-dialog-keychain-dark-1280 "view=settings&dialog=bot&botError=keychain" 1280 800
shot settings-bot-dialog-confirm-dark-1280 "view=settings&dialog=bot&botError=confirm" 1280 800
shot settings-bot-dialog-long-dark-1280 "view=settings&dialog=bot&state=long" 1280 800
shot settings-bot-dialog-long-light-1280 "view=settings&dialog=bot&state=long&theme=light" 1280 800
shot settings-bot-dialog-long-dark-1024 "view=settings&dialog=bot&state=long" 1024 700
shot settings-bot-dialog-long-light-1024 "view=settings&dialog=bot&state=long&theme=light" 1024 700
shot settings-bot-dialog-long-dark-640 "view=settings&dialog=bot&state=long" 640 900
shot settings-bot-dialog-long-light-640 "view=settings&dialog=bot&state=long&theme=light" 640 900
shot settings-bot-dialog-long-dark-zoom200 "view=settings&dialog=bot&state=long" 640 400
shot settings-bot-dialog-long-light-zoom200 "view=settings&dialog=bot&state=long&theme=light" 640 400
shot settings-dirty-dark-1280 "view=settings&dirty=1" 1280 800
shot settings-dirty-dark-1024 "view=settings&dirty=1" 1024 700

# MSW-115: automatic backups, the restore wizard, and the single-writer guard.
shot settings-backups-populated-dark-1280 "view=settings&scroll=backups" 1280 800
shot settings-backups-populated-light-1280 "view=settings&scroll=backups" 1280 800
shot settings-backups-populated-dark-1024 "view=settings&scroll=backups" 1024 700
shot settings-backups-populated-light-1024 "view=settings&scroll=backups" 1024 700
shot settings-backups-empty-dark-1280 "view=settings&backup=empty&scroll=backups" 1280 800
shot settings-backups-empty-light-1280 "view=settings&backup=empty&scroll=backups" 1280 800
shot settings-backups-empty-dark-1024 "view=settings&backup=empty&scroll=backups" 1024 700
shot settings-backups-empty-light-1024 "view=settings&backup=empty&scroll=backups" 1024 700
shot settings-backups-error-dark-1280 "view=settings&backup=error&scroll=backups" 1280 800
shot settings-backups-error-light-1280 "view=settings&backup=error&scroll=backups" 1280 800
shot settings-backups-error-dark-1024 "view=settings&backup=error&scroll=backups" 1024 700
shot settings-backups-error-light-1024 "view=settings&backup=error&scroll=backups" 1024 700
shot settings-backups-loading-dark-1280 "view=settings&backup=loading&scroll=backups" 1280 800
shot settings-backups-loading-light-1280 "view=settings&backup=loading&scroll=backups" 1280 800
shot settings-backups-loading-dark-1024 "view=settings&backup=loading&scroll=backups" 1024 700
shot settings-backups-loading-light-1024 "view=settings&backup=loading&scroll=backups" 1024 700
shot settings-backups-last-failure-dark-1280 "view=settings&backup=last-failure&scroll=backups" 1280 800
shot settings-backups-last-failure-light-1280 "view=settings&backup=last-failure&scroll=backups" 1280 800
shot settings-backups-last-failure-dark-1024 "view=settings&backup=last-failure&scroll=backups" 1024 700
shot settings-backups-last-failure-light-1024 "view=settings&backup=last-failure&scroll=backups" 1024 700
shot settings-backups-locked-dark-1280 "view=settings&backup=locked&scroll=backups" 1280 800
shot settings-backups-locked-light-1280 "view=settings&backup=locked&scroll=backups" 1280 800
shot settings-backups-locked-dark-1024 "view=settings&backup=locked&scroll=backups" 1024 700
shot settings-backups-locked-light-1024 "view=settings&backup=locked&scroll=backups" 1024 700
shot settings-backups-long-dark-1280 "view=settings&backup=long&scroll=backups" 1280 800
shot settings-backups-long-light-1280 "view=settings&backup=long&scroll=backups" 1280 800
shot settings-backups-long-dark-1024 "view=settings&backup=long&scroll=backups" 1024 700
shot settings-backups-long-light-1024 "view=settings&backup=long&scroll=backups" 1024 700
shot settings-backups-foreign-dark-1280 "view=settings&backup=foreign&scroll=backups" 1280 800
shot settings-backups-foreign-light-1280 "view=settings&backup=foreign&scroll=backups" 1280 800
shot settings-backups-foreign-dark-1024 "view=settings&backup=foreign&scroll=backups" 1024 700
shot settings-backups-foreign-light-1024 "view=settings&backup=foreign&scroll=backups" 1024 700
shot settings-backups-no-lock-dark-1280 "view=settings&backup=no-lock&scroll=backups" 1280 800
shot settings-backups-no-lock-light-1280 "view=settings&backup=no-lock&scroll=backups" 1280 800
shot settings-backups-no-lock-dark-1024 "view=settings&backup=no-lock&scroll=backups" 1024 700
shot settings-backups-no-lock-light-1024 "view=settings&backup=no-lock&scroll=backups" 1024 700
shot settings-gateway-foreign-dark-1280 "view=settings&backup=foreign" 1280 800
shot settings-gateway-lost-dark-1280 "view=settings&backup=lost" 1280 800
shot settings-gateway-no-lock-dark-1280 "view=settings&backup=no-lock" 1280 800
shot settings-gateway-status-error-dark-1280 "view=settings&backup=status-error" 1280 800
shot settings-gateway-foreign-light-1024 "view=settings&backup=foreign&theme=light" 1024 700
shot settings-gateway-lost-light-1024 "view=settings&backup=lost&theme=light" 1024 700
shot settings-gateway-no-lock-light-1024 "view=settings&backup=no-lock&theme=light" 1024 700
shot settings-backups-lost-dark-1280 "view=settings&backup=lost&scroll=backups" 1280 800
shot settings-backups-lost-light-1280 "view=settings&backup=lost&scroll=backups" 1280 800
shot settings-backups-lost-dark-1024 "view=settings&backup=lost&scroll=backups" 1024 700
shot settings-backups-lost-light-1024 "view=settings&backup=lost&scroll=backups" 1024 700
shot settings-backups-status-error-dark-1280 "view=settings&backup=status-error&scroll=backups" 1280 800
shot settings-backups-status-error-light-1280 "view=settings&backup=status-error&scroll=backups" 1280 800
shot settings-backups-status-error-dark-1024 "view=settings&backup=status-error&scroll=backups" 1024 700
shot settings-backups-status-error-light-1024 "view=settings&backup=status-error&scroll=backups" 1024 700
shot settings-backups-folder-changed-dark-1280 "view=settings&backup=long&notice=folder-changed&scroll=backups" 1280 800
shot settings-backups-folder-changed-light-1280 "view=settings&backup=long&notice=folder-changed&scroll=backups" 1280 800
shot settings-backups-folder-changed-dark-1024 "view=settings&backup=long&notice=folder-changed&scroll=backups" 1024 700
shot settings-backups-folder-changed-light-1024 "view=settings&backup=long&notice=folder-changed&scroll=backups" 1024 700
shot settings-restore-list-dark-1280 "view=settings&dialog=restore" 1280 800
shot settings-restore-list-light-1280 "view=settings&dialog=restore" 1280 800
shot settings-restore-list-dark-1024 "view=settings&dialog=restore" 1024 700
shot settings-restore-list-light-1024 "view=settings&dialog=restore&theme=light" 1024 700
shot settings-restore-list-dark-640 "view=settings&dialog=restore" 640 900
shot settings-restore-list-light-640 "view=settings&dialog=restore&theme=light" 640 900
shot settings-restore-list-dark-zoom200 "view=settings&dialog=restore" 640 400
shot settings-restore-list-light-zoom200 "view=settings&dialog=restore&theme=light" 640 400
shot settings-restore-list-hover-dark-1280 "view=settings&dialog=restore&hover=1" 1280 800
shot settings-restore-list-hover-light-1024 "view=settings&dialog=restore&hover=1&theme=light" 1024 700
shot settings-restore-empty-dark-1280 "view=settings&dialog=restore&restore=empty" 1280 800
shot settings-restore-empty-light-1280 "view=settings&dialog=restore&restore=empty" 1280 800
shot settings-restore-empty-dark-1024 "view=settings&dialog=restore&restore=empty" 1024 700
shot settings-restore-empty-light-1024 "view=settings&dialog=restore&restore=empty" 1024 700
shot settings-restore-nofolder-dark-1280 "view=settings&dialog=restore&restore=nofolder" 1280 800
shot settings-restore-nofolder-light-1280 "view=settings&dialog=restore&restore=nofolder" 1280 800
shot settings-restore-nofolder-dark-1024 "view=settings&dialog=restore&restore=nofolder" 1024 700
shot settings-restore-nofolder-light-1024 "view=settings&dialog=restore&restore=nofolder" 1024 700
shot settings-restore-dense-dark-1280 "view=settings&dialog=restore&restore=dense" 1280 800
shot settings-restore-dense-light-1280 "view=settings&dialog=restore&restore=dense&theme=light" 1280 800
shot settings-restore-dense-dark-1024 "view=settings&dialog=restore&restore=dense" 1024 700
shot settings-restore-dense-light-1024 "view=settings&dialog=restore&restore=dense&theme=light" 1024 700
shot settings-restore-dense-dark-640 "view=settings&dialog=restore&restore=dense" 640 900
shot settings-restore-dense-light-640 "view=settings&dialog=restore&restore=dense&theme=light" 640 900
shot settings-restore-preview-dark-1280 "view=settings&dialog=restore&restore=preview" 1280 800
# D-125: Hide names masks every person in the restore preview.
shot settings-restore-preview-hide-names-dark-1280 "view=settings&dialog=restore&restore=preview&hideNames=1" 1280 800
shot settings-restore-preview-hide-names-light-1280 "view=settings&dialog=restore&restore=preview&hideNames=1&theme=light" 1280 800
shot settings-restore-preview-dark-zoom200 "view=settings&dialog=restore&restore=preview" 640 400
shot settings-restore-preview-light-1280 "view=settings&dialog=restore&restore=preview&theme=light" 1280 800
shot settings-restore-preview-dark-1024 "view=settings&dialog=restore&restore=preview" 1024 700
shot settings-restore-preview-light-1024 "view=settings&dialog=restore&restore=preview&theme=light" 1024 700
shot settings-restore-preview-dark-640 "view=settings&dialog=restore&restore=preview" 640 900
shot settings-restore-preview-light-640 "view=settings&dialog=restore&restore=preview&theme=light" 640 900
shot settings-restore-preview-light-zoom200 "view=settings&dialog=restore&restore=preview&theme=light" 640 400
shot settings-restore-preview-none-dark-1280 "view=settings&dialog=restore&restore=none" 1280 800
shot settings-restore-preview-none-light-1280 "view=settings&dialog=restore&restore=none&theme=light" 1280 800
shot settings-restore-preview-none-dark-1024 "view=settings&dialog=restore&restore=none" 1024 700
shot settings-restore-preview-none-light-1024 "view=settings&dialog=restore&restore=none&theme=light" 1024 700
shot settings-restore-preview-newer-dark-1280 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" 1280 800
shot settings-restore-preview-newer-light-1280 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0&theme=light" 1280 800
shot settings-restore-preview-newer-dark-1024 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" 1024 700
shot settings-restore-preview-newer-light-1024 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0&theme=light" 1024 700
shot settings-restore-preview-newer-dark-640 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" 640 900
shot settings-restore-preview-newer-light-640 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0&theme=light" 640 900
shot settings-restore-preview-newer-dark-zoom200 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" 640 400
shot settings-restore-preview-newer-light-zoom200 "view=settings&dialog=restore&restore=preview&appVersion=99.0.0&theme=light" 640 400
shot settings-restore-preview-transition-dark-1280 "view=settings&dialog=restore&restore=preview&pick=transition" 1280 800
shot settings-restore-done-dark-1280 "view=settings&dialog=restore&restore=done" 1280 800
shot settings-restore-done-light-1280 "view=settings&dialog=restore&restore=done&theme=light" 1280 800
shot settings-restore-done-dark-1024 "view=settings&dialog=restore&restore=done" 1024 700
shot settings-restore-done-light-1024 "view=settings&dialog=restore&restore=done&theme=light" 1024 700
shot settings-restore-done-dark-640 "view=settings&dialog=restore&restore=done" 640 900
shot settings-restore-done-light-640 "view=settings&dialog=restore&restore=done&theme=light" 640 900
shot settings-restore-done-dark-zoom200 "view=settings&dialog=restore&restore=done" 640 400
shot settings-restore-done-light-zoom200 "view=settings&dialog=restore&restore=done&theme=light" 640 400
shot settings-restore-done-no-token-dark-1280 "view=settings&bot=0&dialog=restore&restore=done" 1280 800
shot settings-restore-done-no-token-light-1280 "view=settings&bot=0&dialog=restore&restore=done&theme=light" 1280 800
shot settings-restore-done-no-token-dark-1024 "view=settings&bot=0&dialog=restore&restore=done" 1024 700
shot settings-restore-done-no-token-light-1024 "view=settings&bot=0&dialog=restore&restore=done&theme=light" 1024 700
shot settings-restore-error-dark-1280 "view=settings&dialog=restore&restore=error" 1280 800
shot settings-restore-error-light-1280 "view=settings&dialog=restore&restore=error&theme=light" 1280 800
shot settings-restore-error-dark-1024 "view=settings&dialog=restore&restore=error" 1024 700
shot settings-restore-error-light-1024 "view=settings&dialog=restore&restore=error&theme=light" 1024 700
shot settings-restore-damaged-dark-1280 "view=settings&dialog=restore&restore=damaged" 1280 800
shot settings-restore-damaged-light-1024 "view=settings&dialog=restore&restore=damaged&theme=light" 1024 700
shot settings-restore-folder-error-dark-1280 "view=settings&dialog=restore&restore=folder-error" 1280 800
shot settings-restore-folder-error-light-1280 "view=settings&dialog=restore&restore=folder-error&theme=light" 1280 800
shot settings-restore-folder-error-dark-1024 "view=settings&dialog=restore&restore=folder-error" 1024 700
shot settings-restore-folder-error-light-1024 "view=settings&dialog=restore&restore=folder-error&theme=light" 1024 700
shot settings-restore-failed-dark-1280 "view=settings&dialog=restore&restore=failed" 1280 800
shot settings-restore-failed-light-1280 "view=settings&dialog=restore&restore=failed&theme=light" 1280 800
shot settings-restore-failed-dark-1024 "view=settings&dialog=restore&restore=failed" 1024 700
shot settings-restore-failed-light-1024 "view=settings&dialog=restore&restore=failed&theme=light" 1024 700
shot settings-restore-failed-dark-640 "view=settings&dialog=restore&restore=failed" 640 900
shot settings-restore-failed-light-640 "view=settings&dialog=restore&restore=failed&theme=light" 640 900
shot settings-restore-failed-dark-zoom200 "view=settings&dialog=restore&restore=failed" 640 400
shot settings-restore-failed-light-zoom200 "view=settings&dialog=restore&restore=failed&theme=light" 640 400
shot settings-restore-applied-dark-1280 "view=settings&dialog=restore&restore=applied" 1280 800
shot settings-restore-applied-light-1280 "view=settings&dialog=restore&restore=applied&theme=light" 1280 800
shot settings-restore-applied-dark-1024 "view=settings&dialog=restore&restore=applied" 1024 700
shot settings-restore-applied-light-1024 "view=settings&dialog=restore&restore=applied&theme=light" 1024 700
shot settings-restore-done-none-dark-1280 "view=settings&dialog=restore&restore=done&staleness=none" 1280 800
shot settings-restore-done-none-light-1280 "view=settings&dialog=restore&restore=done&staleness=none&theme=light" 1280 800
shot settings-restore-done-none-dark-1024 "view=settings&dialog=restore&restore=done&staleness=none" 1024 700
shot settings-restore-done-none-light-1024 "view=settings&dialog=restore&restore=done&staleness=none&theme=light" 1024 700
shot settings-restore-busy-dark-1280 "view=settings&dialog=restore&restore=busy" 1280 800
shot settings-restore-busy-light-1280 "view=settings&dialog=restore&restore=busy&theme=light" 1280 800
shot settings-restore-busy-dark-1024 "view=settings&dialog=restore&restore=busy" 1024 700
shot settings-restore-busy-light-1024 "view=settings&dialog=restore&restore=busy&theme=light" 1024 700
shot settings-restore-busy-dark-640 "view=settings&dialog=restore&restore=busy" 640 900
shot settings-restore-busy-light-640 "view=settings&dialog=restore&restore=busy&theme=light" 640 900
shot settings-restore-busy-dark-zoom200 "view=settings&dialog=restore&restore=busy" 640 400
shot settings-restore-busy-light-zoom200 "view=settings&dialog=restore&restore=busy&theme=light" 640 400
shot settings-purge-dialog-dark-1280 "view=settings&dialog=purge&scroll=backups" 1280 800
shot settings-purge-dialog-light-1280 "view=settings&dialog=purge&scroll=backups" 1280 800
shot settings-purge-dialog-dark-1024 "view=settings&dialog=purge&scroll=backups" 1024 700
shot settings-purge-dialog-light-1024 "view=settings&dialog=purge&scroll=backups" 1024 700
shot settings-purge-dialog-armed-dark-1280 "view=settings&dialog=purge&armed=1&scroll=backups" 1280 800
shot settings-purge-dialog-busy-dark-1280 "view=settings&dialog=purge&busy=1&scroll=backups" 1280 800
shot settings-purge-dialog-busy-light-1280 "view=settings&dialog=purge&busy=1&scroll=backups&theme=light" 1280 800
shot settings-purge-dialog-busy-dark-1024 "view=settings&dialog=purge&busy=1&scroll=backups" 1024 700
shot settings-purge-dialog-busy-light-1024 "view=settings&dialog=purge&busy=1&scroll=backups&theme=light" 1024 700
shot settings-takeover-dialog-dark-1280 "view=settings&dialog=takeover&backup=foreign&scroll=backups" 1280 800
shot settings-takeover-dialog-light-1280 "view=settings&dialog=takeover&backup=foreign&scroll=backups" 1280 800
shot settings-takeover-dialog-dark-1024 "view=settings&dialog=takeover&backup=foreign&scroll=backups" 1024 700
shot settings-takeover-dialog-light-1024 "view=settings&dialog=takeover&backup=foreign&scroll=backups" 1024 700
shot settings-restore-check-waiting-dark-1280 "view=settings&backup=restore-waiting&scroll=backups" 1280 800
shot settings-restore-check-waiting-light-1280 "view=settings&backup=restore-waiting&scroll=backups" 1280 800
shot settings-restore-check-waiting-dark-1024 "view=settings&backup=restore-waiting&scroll=backups" 1024 700
shot settings-restore-check-blocked-dark-1280 "view=settings&backup=restore-blocked&scroll=backups" 1280 800
shot settings-restore-check-blocked-light-1280 "view=settings&backup=restore-blocked&scroll=backups" 1280 800
shot settings-restore-check-blocked-dark-1024 "view=settings&backup=restore-blocked&scroll=backups" 1024 700
shot settings-restore-check-other-bot-dark-1280 "view=settings&backup=restore-other-bot&scroll=backups" 1280 800
shot settings-restore-check-other-bot-light-1280 "view=settings&backup=restore-other-bot&scroll=backups" 1280 800
shot settings-restore-check-other-bot-dark-1024 "view=settings&backup=restore-other-bot&scroll=backups" 1024 700
shot settings-restore-check-other-bot-dark-640 "view=settings&backup=restore-other-bot&scroll=backups" 640 900
shot settings-restore-check-other-bot-light-640 "view=settings&backup=restore-other-bot&scroll=backups" 640 900
shot settings-restore-check-other-bot-dark-zoom200 "view=settings&backup=restore-other-bot&scroll=backups" 640 400
shot settings-restore-check-other-bot-light-zoom200 "view=settings&backup=restore-other-bot&scroll=backups" 640 400
shot settings-restore-check-others-dark-1280 "view=settings&backup=restore-others&scroll=backups" 1280 800
shot settings-restore-check-others-light-1280 "view=settings&backup=restore-others&scroll=backups" 1280 800
shot settings-restore-check-others-dark-1024 "view=settings&backup=restore-others&scroll=backups" 1024 700
shot settings-restore-check-finished-dark-1280 "view=settings&backup=restore-finished&scroll=backups" 1280 800
shot settings-restore-check-finished-light-1280 "view=settings&backup=restore-finished&scroll=backups" 1280 800
shot settings-restore-check-finished-dark-1024 "view=settings&backup=restore-finished&scroll=backups" 1024 700
shot settings-send-to-others-dialog-dark-1280 "view=settings&dialog=send-to-others&backup=restore-blocked&scroll=backups" 1280 800
shot settings-send-to-others-dialog-light-1280 "view=settings&dialog=send-to-others&backup=restore-blocked&scroll=backups" 1280 800
shot settings-send-to-others-dialog-dark-1024 "view=settings&dialog=send-to-others&backup=restore-blocked&scroll=backups" 1024 700
shot settings-takeover-dialog-armed-dark-1280 "view=settings&dialog=takeover&backup=foreign&armed=1&scroll=backups" 1280 800
shot settings-takeover-dialog-busy-dark-1280 "view=settings&dialog=takeover&backup=foreign&busy=1&scroll=backups" 1280 800
shot settings-takeover-dialog-busy-light-1280 "view=settings&dialog=takeover&backup=foreign&busy=1&scroll=backups&theme=light" 1280 800
shot settings-takeover-dialog-busy-dark-1024 "view=settings&dialog=takeover&backup=foreign&busy=1&scroll=backups" 1024 700
shot settings-takeover-dialog-busy-light-1024 "view=settings&dialog=takeover&backup=foreign&busy=1&scroll=backups&theme=light" 1024 700
shot mission-bot-foreign-dark-1280 "view=mission&backup=foreign" 1280 800
shot mission-bot-foreign-light-1280 "view=mission&backup=foreign&theme=light" 1280 800
shot mission-bot-foreign-light-1024 "view=mission&backup=foreign&theme=light" 1024 700
shot mission-newer-copy-dark-1280 "view=mission&backup=foreign-newer" 1280 800
shot mission-newer-copy-light-1280 "view=mission&backup=foreign-newer&theme=light" 1280 800
shot people-readonly-dark-1280 "view=people&backup=foreign" 1280 800
shot people-readonly-light-1280 "view=people&backup=foreign&theme=light" 1280 800
shot mission-bot-lost-dark-1280 "view=mission&backup=lost" 1280 800
shot mission-bot-lost-light-1024 "view=mission&backup=lost&theme=light" 1024 700
shot mission-bot-no-lock-dark-1280 "view=mission&backup=no-lock" 1280 800
shot mission-bot-no-lock-light-1024 "view=mission&backup=no-lock&theme=light" 1024 700

shot reveal-populated-dark-1280 "view=reveal&stream=0" 1280 800
shot reveal-stream-safe-dark-1280 "view=reveal" 1280 800
shot reveal-stream-safe-light-1280 "view=reveal&theme=light" 1280 800
shot reveal-stream-safe-tools-dark-1280 "view=reveal&section=tools" 1280 800
shot reveal-stream-safe-tools-light-1280 "view=reveal&theme=light&section=tools" 1280 800
shot reveal-populated-light-1280 "view=reveal&stream=0" 1280 800
shot reveal-populated-dark-1024 "view=reveal&stream=0" 1024 700
shot reveal-populated-dark-640 "view=reveal&stream=0" 640 900
shot reveal-populated-light-640 "view=reveal&stream=0" 640 900
shot reveal-empty-dark-1024 "view=reveal&state=empty" 1024 700
shot reveal-loading-dark-1024 "view=reveal&state=loading" 1024 700
shot reveal-error-dark-1024 "view=reveal&state=error" 1024 700
shot reveal-stream-safe-dark-1024 "view=reveal" 1024 700
shot reveal-populated-light-1024 "view=reveal&stream=0" 1024 700
shot reveal-dense-dark-1280 "view=reveal&stream=0&state=dense" 1280 800
shot reveal-dense-dark-1024 "view=reveal&stream=0&state=dense" 1024 700
shot reveal-dense-light-1280 "view=reveal&stream=0&state=dense" 1280 800
shot reveal-dense-light-1024 "view=reveal&stream=0&state=dense" 1024 700
shot reveal-dense-dark-640 "view=reveal&stream=0&state=dense" 640 900
shot reveal-dense-light-640 "view=reveal&stream=0&state=dense" 640 900
# D-124: a queue reveal stays blocked and names the tracks that are still out.
shot reveal-queue-blocked-dark-1280 "view=reveal&state=queue&stream=0" 1280 1400
shot reveal-queue-blocked-light-1280 "view=reveal&state=queue&stream=0&theme=light" 1280 1400
shot reveal-queue-blocked-dark-1024 "view=reveal&state=queue&stream=0" 1024 1200
pwshot reveal-queue-blockers-dark-1280 "view=reveal&state=queue&stream=0" 1280 900 bottom
pwshot reveal-queue-blockers-light-1280 "view=reveal&state=queue&stream=0&theme=light" 1280 900 bottom
# D-125: the blocked card offers the same Stop the queue confirmation.
shot reveal-queue-stop-dark-1280 "view=reveal&state=queue&stream=0&dialog=stop-queue" 1280 800
shot reveal-queue-stop-light-1280 "view=reveal&state=queue&stream=0&dialog=stop-queue&theme=light" 1280 800
# D-126: a stopped queue names its open turns and keeps Publish off.
shot reveal-queue-stopped-dark-1280 "view=reveal&state=queue&queueStopped=1&stream=0" 1280 1400
shot reveal-queue-stopped-light-1280 "view=reveal&state=queue&queueStopped=1&stream=0&theme=light" 1280 1400
shot reveal-queue-title-ended-dark-1280 "view=reveal&state=queue&queueStopped=1&titleWindow=passed&stream=0" 1280 1000
# D-125: Hide names masks each blocker in the Publish dialog.
shot mission-queue-publish-hide-names-dark-1280 "view=mission&state=queue&dialog=reveal&hideNames=1" 1280 800
shot reveal-dense-dark-zoom200 "view=reveal&stream=0&state=dense" 640 1600
shot reveal-dense-light-zoom200 "view=reveal&stream=0&state=dense" 640 1600
shot reveal-long-dark-1280 "view=reveal&stream=0&state=long" 1280 800
shot reveal-long-dark-1024 "view=reveal&stream=0&state=long" 1024 700
shot reveal-gap-dark-1280 "view=reveal&stream=0&state=reveal-ready&track=S37GD2&section=lineage" 1280 800
shot reveal-empty-dark-1280 "view=reveal&state=empty" 1280 800
shot reveal-loading-dark-1280 "view=reveal&state=loading" 1280 800
shot reveal-error-dark-1280 "view=reveal&state=error" 1280 800
shot reveal-credits-dark-1280 "view=reveal&stream=0&section=credits" 1280 800
shot reveal-credits-light-1280 "view=reveal&stream=0&section=credits" 1280 800
shot reveal-credits-dark-1024 "view=reveal&stream=0&section=credits" 1024 700
shot reveal-untitled-dark-1280 "view=reveal&stream=0&state=untitled" 1280 800
shot reveal-untitled-light-1280 "view=reveal&stream=0&state=untitled" 1280 800
shot reveal-untitled-dark-1024 "view=reveal&stream=0&state=untitled" 1024 700
shot reveal-comments-dark-1280 "view=reveal&stream=0&state=reveal-ready&track=S37GD2&section=comments" 1280 800
shot reveal-comments-dark-1024 "view=reveal&stream=0&state=reveal-ready&track=S37GD2&section=comments" 1024 700
shot reveal-publish-dark-1280 "view=reveal&state=reveal-ready&stream=0&dialog=publish" 1280 800
shot reveal-publish-dark-1024 "view=reveal&state=reveal-ready&stream=0&dialog=publish" 1024 700
shot reveal-publish-light-1280 "view=reveal&state=reveal-ready&stream=0&dialog=publish" 1280 800
shot reveal-publish-light-1024 "view=reveal&state=reveal-ready&stream=0&dialog=publish" 1024 700
shot reveal-redact-dark-1280 "view=reveal&stream=0&state=reveal-ready&track=S37GD2&dialog=redact" 1280 800
shot reveal-redact-dark-1024 "view=reveal&stream=0&state=reveal-ready&track=S37GD2&dialog=redact" 1024 700
shot reveal-blocked-dark-1280 "view=reveal&stream=0&dialog=publish&blocked=1" 1280 800
shot reveal-blocked-light-1280 "view=reveal&stream=0&dialog=publish&blocked=1" 1280 800
shot reveal-blocked-dark-1024 "view=reveal&stream=0&dialog=publish&blocked=1" 1024 700
shot reveal-blocked-light-1024 "view=reveal&stream=0&dialog=publish&blocked=1" 1024 700
shot reveal-blocked-dark-640 "view=reveal&stream=0&dialog=publish&blocked=1" 640 900
shot reveal-blocked-light-640 "view=reveal&stream=0&dialog=publish&blocked=1" 640 900
shot reveal-blocked-dark-zoom200 "view=reveal&stream=0&dialog=publish&blocked=1" 640 1600
shot reveal-blocked-light-zoom200 "view=reveal&stream=0&dialog=publish&blocked=1" 640 1600
shot reveal-untitled-dark-1280 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 1280 800
shot reveal-untitled-light-1280 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 1280 800
shot reveal-untitled-dark-1024 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 1024 700
shot reveal-untitled-light-1024 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 1024 700
shot reveal-untitled-dark-640 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 640 900
shot reveal-untitled-light-640 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 640 900
shot reveal-untitled-dark-zoom200 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 640 1600
shot reveal-untitled-light-zoom200 "view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish" 640 1600
shot mission-reveal-untitled-dark-1280 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 1280 800
shot mission-reveal-untitled-light-1280 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 1280 800
shot mission-reveal-untitled-dark-1024 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 1024 700
shot mission-reveal-untitled-light-1024 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 1024 700
shot mission-reveal-untitled-dark-640 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 640 900
shot mission-reveal-untitled-light-640 "view=mission&state=reveal-ready&titles=missing&dialog=reveal" 640 900
shot reveal-published-dark-1280 "view=reveal&state=published&stream=0&published=1" 1280 800
shot reveal-published-light-1280 "view=reveal&state=published&stream=0&published=1" 1280 800
shot reveal-published-dark-1024 "view=reveal&state=published&stream=0&published=1" 1024 700
shot reveal-populated-dark-zoom200 "view=reveal&stream=0" 640 1600
shot reveal-stream-safe-dark-zoom200 "view=reveal" 640 1600

shot audit-empty-dark-1280 "view=audit&state=empty" 1280 800
shot audit-loading-dark-1280 "view=audit&state=loading" 1280 800
shot audit-populated-dark-1280 "view=audit" 1280 800
shot audit-populated-light-1280 "view=audit&theme=light" 1280 800
shot audit-error-dark-1280 "view=audit&state=error" 1280 800
shot audit-long-dark-1280 "view=audit&state=long" 1280 800
shot audit-dense-dark-1280 "view=audit&state=dense" 1280 800
shot audit-populated-dark-1024 "view=audit" 1024 700
shot audit-populated-dark-640 "view=audit" 640 900
shot audit-populated-dark-zoom200 "view=audit" 640 1600

# MSW-165: the five short help pages, and one light peer.
shot help-what-dark-1280 "view=help&help=what" 1280 800
shot help-what-light-1280 "view=help&help=what" 1280 800
shot help-what-dark-1024 "view=help&help=what" 1024 700
shot help-what-dark-640 "view=help&help=what" 640 900
shot help-join-dark-1280 "view=help&help=join" 1280 800
shot help-rounds-dark-1280 "view=help&help=rounds" 1280 800
shot help-reveal-dark-1280 "view=help&help=reveal" 1280 800
shot help-recovery-dark-1280 "view=help&help=recovery" 1280 800

# One browser captures the whole matrix. The driver fails when a state does not
# settle, because a moving page cannot be a hard gate (MSW-256).
UI_DIR="$PWD/ui" CHROMIUM_PATH="$(command -v "$CHROMIUM")" \
  node "$WORK/shot.mjs" "$JOBS" "$OUT"

# The planner captures must show the real page, not the global error panel.
# The check reads the same URL that the driver captured.
while IFS=$'\t' read -r name url width height scroll actions theme; do
  if [[ "$name" != plan-* || "$name" == *-error-* ]]; then
    continue
  fi
  dom="$("$CHROMIUM" \
    --headless=new \
    --no-sandbox \
    --disable-gpu \
    --hide-scrollbars \
    --run-all-compositor-stages-before-draw \
    --user-data-dir="$PROFILE" \
    --window-size="$width,$height" \
    --virtual-time-budget=4000 \
    --dump-dom \
    "$url" 2>/dev/null)"
  if [[ "$dom" == *"The local service did not answer"* || "$dom" == *"Local service unavailable"* ]]; then
    echo "capture $name rendered the global error panel" >&2
    exit 1
  fi
  case "$name" in
    plan-participant-view-*)
      if [[ "$dom" != *"Participant view</h1>"* ]]; then
        echo "capture $name did not render the participant view" >&2
        exit 1
      fi
      ;;
    plan-full-*|plan-graph-*|plan-populated-dark-zoom200)
      if [[ "$dom" != *"Schedule planner</h1>"* ]]; then
        echo "capture $name did not render the planner" >&2
        exit 1
      fi
      ;;
  esac
done <"$JOBS"


assert_text() {
  local name="$1"
  local query="$2"
  local needle="$3"
  local theme="${4:-dark}"
  local url="http://localhost:$PORT/?demo=1&static=1&theme=$theme&$query"
  local dom
  dom="$("$CHROMIUM" \
    --headless=new \
    --no-sandbox \
    --disable-gpu \
    --disable-dev-shm-usage \
    --hide-scrollbars \
    --run-all-compositor-stages-before-draw \
    --user-data-dir="$PROFILE" \
    --virtual-time-budget=4000 \
    --dump-dom \
    "$url" 2>/dev/null)"
  if [[ "$dom" != *"$needle"* ]]; then
    echo "capture $name did not render the expected text: $needle" >&2
    exit 1
  fi
  echo "verified $name"
}

# D-117: an expiry opens no card; it is one gap reason on the Queue card.
assert_text people-menu "view=people&state=not-started&menu=first" "Away dates (before the lock)"
assert_text people-away-closed-menu "view=people&menu=first" "Away dates (before the lock)"
assert_text mission-queue-stop "view=mission&state=queue&dialog=stop-queue" "Stop the queue?"
assert_text mission-queue-stopped "view=mission&state=queue&queueStopped=1" "final editors have until"
assert_text mission-queue-pack-closed "view=mission&state=queue&packReview=1" "The queue has started. Keep the seed, or remove them from the swap."
assert_text reveal-queue-stopped "view=reveal&state=queue&queueStopped=1&stream=0" "The queue is stopped."
assert_text mission-queue-title-ended "view=mission&state=queue&queueStopped=1&titleWindow=passed" "the title window ended"
assert_text reveal-queue-title-ended "view=reveal&state=queue&queueStopped=1&titleWindow=passed&stream=0" "The title window ended"
assert_text queue-page-stopped "view=plan&state=queue&queueStopped=1" "Final editors have until"
assert_text mission-queue-paused "view=mission&state=queue&paused=1" "Stop the queue"
assert_text queue-page-stopped-paused "view=plan&state=queue&queueStopped=1&queuePaused=1" "The title window waits until you resume"
assert_text people-queue-open-schedule "view=people&state=queue&openSchedule=1" "who edited what so far"
assert_text people-paused-due "view=people&state=default&paused=1&turn=holding" "Due time on hold until you resume"
assert_text mission-queue-publish-hide-names "view=mission&state=queue&dialog=reveal&hideNames=1" "Track 10 still needs a turn."
assert_text reveal-queue-blockers "view=reveal&state=queue&stream=0" "Stop the queue"
assert_text settings-restore-preview-hide-names "view=settings&dialog=restore&restore=preview&hideNames=1" "A person"
assert_text setup-queue-open-schedule "view=setup&state=seed-setup&mode=Queue&visibility=Open" "who edited what so far"
assert_text people-delivery-risk "view=people&risk=1" "participants did not get the join DM"
# R10: the add-person captures must show the dialog, never the load-error page.
assert_text people-add-person "view=people&dialog=add-person&person=1184276030002" "Add a person"
assert_text plan-infeasible "view=plan&state=infeasible" "Raise the tracks to edit for the person named in the notice."
assert_text reveal-redact "view=reveal&stream=0&state=reveal-ready&track=S37GD2&dialog=redact" "Redact this comment?"
assert_text setup-queue-basics "view=setup&state=queue" "Claim reminder"
assert_text setup-locked "view=setup" "Event settings"
assert_text setup-locked "view=setup" "Fields you can still change are open"
# MSW-233: the capture asserts the real label of every control that copy names.
assert_text settings-restore-list "view=settings&dialog=restore" ">Cancel<"
assert_text settings-restore-list "view=settings&dialog=restore" ">Check backup<"
assert_text settings-restore-preview "view=settings&dialog=restore&restore=preview" ">Back<"
assert_text settings-restore-preview "view=settings&dialog=restore&restore=preview" "The check passed."
assert_text settings-restore-preview-newer "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" "This app cannot restore this backup."
assert_text settings-restore-preview-newer "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" "choose Check backup."
assert_text settings-restore-preview-newer "view=settings&dialog=restore&restore=preview&appVersion=99.0.0" ">Back<"
assert_text settings-restore-failed "view=settings&dialog=restore&restore=failed" "Then choose Check backup."
assert_text settings-restore-failed "view=settings&dialog=restore&restore=failed" ">Check backup<"
assert_text settings-restore-busy "view=settings&dialog=restore&restore=busy" "Restoring… Do not close the app."
assert_text settings-restore-busy "view=settings&dialog=restore&restore=busy" "A restore cannot be cancelled once it starts."
assert_text settings-restore-folder-error "view=settings&dialog=restore&restore=folder-error" ">Retry<"
assert_text settings-bot-dialog-long "view=settings&dialog=bot&state=long" ">Remove connection<"
assert_text settings-bot-dialog-long "view=settings&dialog=bot&state=long" "Remove this connection"
assert_text settings-bot-token-replace "view=settings&dialog=bot&botReplace=1" "Enter the key for the bot account that was connected"
assert_text settings-bot-token-replace "view=settings&dialog=bot&botReplace=1" "The app replaces the saved key."
assert_text settings-restore-check-other-bot "view=settings&backup=restore-other-bot&scroll=backups" "Choose Paste a new key."
assert_text settings-restore-check-other-bot "view=settings&backup=restore-other-bot&scroll=backups" ">Paste a new key<"
assert_text help-what "view=help&help=what" "How separate tracks become one album."
# D-124: the new review states show the copy they prove.
assert_text mission-hide-names "view=mission&state=default&packReview=1&hideNames=1" "A track (a person, late)"
assert_text mission-reopen "view=mission&state=not-started&dialog=reopen" "The draft schedule is set aside"
assert_text reveal-queue-blocked "view=reveal&state=queue&stream=0" "Publish opens when the queue is done"
assert_text mission-queue-host-files "view=mission&state=queue" "Download runbook"
