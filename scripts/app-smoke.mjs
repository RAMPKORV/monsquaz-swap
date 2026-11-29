#!/usr/bin/env node
// Drive the built Tauri app through tauri-driver (WebDriver). Not the browser
// demo and not mocks. scripts/app-smoke.sh starts the display, the driver,
// and clean data folders, then runs this file. The checks are the automated
// part of the basic sanity pass in ai-rules/WORKFLOW.md.
//
// Usage: node scripts/app-smoke.mjs <app-binary> <screenshot-dir>

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [app, shots = "target/app-smoke"] = process.argv.slice(2);
if (!app) {
  console.error("usage: node scripts/app-smoke.mjs <app-binary> [screenshot-dir]");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });

const DRIVER = process.env.TAURI_DRIVER_URL ?? "http://127.0.0.1:4444";
const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
let session = "";
let step = "start";

async function wd(method, path, body) {
  const response = await fetch(`${DRIVER}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = await response.json().catch(() => ({}));
  if (!response.ok) {
    throw new Error(`${method} ${path}: ${JSON.stringify(json.value ?? json)}`);
  }
  return json.value;
}

const run = (script, ...args) =>
  wd("POST", `/session/${session}/execute/sync`, { script, args });

async function sleep(milliseconds) {
  await new Promise((resolve) => setTimeout(resolve, milliseconds));
}

async function until(what, check, timeout = 15000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    last = await check().catch((error) => error);
    if (last && !(last instanceof Error)) {
      return last;
    }
    await sleep(200);
  }
  throw new Error(`timed out: ${what}${last instanceof Error ? ` (${last.message})` : ""}`);
}

async function screenshot(name) {
  const png = await wd("GET", `/session/${session}/screenshot`).catch(() => null);
  if (png) {
    writeFileSync(join(shots, `${name}.png`), Buffer.from(png, "base64"));
  }
}

/** Click the first visible button or link whose text or label matches. */
async function click(label) {
  const id = await until(`button "${label}"`, async () => {
    const found = await run(
      `const want = arguments[0];
       const nodes = [...document.querySelectorAll("button, a, [role=button], summary")];
       return nodes.find((node) => {
         const names = [
           node.getAttribute("aria-label"),
           node.querySelector(".nav-item__label")?.textContent,
           node.textContent,
         ].map((name) => (name || "").trim());
         return node.offsetParent !== null && !node.disabled &&
           names.some((name) => name === want || name.endsWith(" " + want));
       }) || null;`,
      label,
    );
    return found?.[ELEMENT] ?? null;
  });
  await wd("POST", `/session/${session}/element/${id}/click`, {});
}

const bodyText = () => run("return document.body.innerText;");

/** Fail on an error state, the old jargon, or a console error. */
async function assertHealthy(where) {
  const text = await bodyText();
  const bad = [
    "Couldn't start",
    "Local service unavailable",
    "local service",
    "Connection problem",
    "Service down",
  ].find((phrase) => text.includes(phrase));
  if (bad) {
    throw new Error(`${where}: the page shows "${bad}"`);
  }
  const errorPanel = await run("return document.querySelector('.state-panel--error') !== null;");
  if (errorPanel) {
    throw new Error(`${where}: the page shows an error state`);
  }
  const errors = await run("return window.__smokeErrors || [];");
  if (errors.length > 0) {
    throw new Error(`${where}: console errors:\n${errors.join("\n")}`);
  }
}

/**
 * Fail when the open dialog shows an opaque Discord id or asks for one.
 * D-077: the app must not ask for a value that it already knows.
 */
async function assertNoOpaqueId(where) {
  const problem = await run(`
    const fieldLabels = [...document.querySelectorAll("[role=dialog] input, [role=dialog] textarea, [role=dialog] select")]
      .filter((field) => field.offsetParent !== null)
      .map((field) => {
        const id = field.getAttribute("id") || "";
        const label = field.getAttribute("aria-label") ||
          (id ? document.querySelector('label[for="' + id + '"]')?.textContent : "") ||
          field.getAttribute("placeholder") || "";
        return label.trim();
      });
    const askedForId = fieldLabels.find((label) => /(^|\\s)id($|\\s)/i.test(label));
    if (askedForId) return 'a field asks for "' + askedForId + '"';
    const snowflake = document.body.innerText.match(/\\b\\d{17,}\\b/);
    if (snowflake) return "the screen shows the numeric id " + snowflake[0];
    return "";
  `);
  if (problem) {
    throw new Error(`${where}: ${problem}`);
  }
}

/**
 * Scroll the main content to the bottom and require the sidebar to stay put.
 * The first and last sidebar items must still be inside the window.
 */
async function assertSidebarStays(where) {
  const problem = await run(`
    const main = document.querySelector("#main");
    const items = [...document.querySelectorAll(".sidebar .nav-item")];
    if (!main || items.length < 2) return "the shell is not on the page";
    main.scrollTop = main.scrollHeight;
    const visible = (item) => {
      const box = item.getBoundingClientRect();
      return box.height > 0 && box.top >= -1 && box.bottom <= window.innerHeight + 1;
    };
    const first = items[0];
    const last = items[items.length - 1];
    if (!visible(first) || !visible(last)) {
      const box = last.getBoundingClientRect();
      return "the sidebar moved: the last item ends at " + Math.round(box.bottom) +
        " of " + window.innerHeight;
    }
    return "";
  `);
  if (problem) {
    throw new Error(`${where}: ${problem}`);
  }
}

/** Visible top-level X windows other than the app window. */
function xWindows() {
  try {
    return execFileSync("xdotool", ["search", "--onlyvisible", "--name", "."], {
      encoding: "utf8",
    })
      .split("\n")
      .filter(Boolean);
  } catch {
    return [];
  }
}

function windowName(id) {
  try {
    return execFileSync("xdotool", ["getwindowname", id], { encoding: "utf8" }).trim();
  } catch {
    return "";
  }
}

/** Press a button and require a native file dialog. Then close it. */
async function expectNativeDialog(label) {
  const before = new Set(xWindows());
  await click(label);
  const dialog = await until(`a native dialog after "${label}"`, async () => {
    const fresh = xWindows().filter((id) => !before.has(id));
    return fresh.find((id) => windowName(id) !== "Monsquaz Swap") ?? null;
  }, 10000);
  console.log(`  native dialog "${windowName(dialog)}" opened for "${label}"`);
  execFileSync("xdotool", ["windowfocus", "--sync", dialog, "key", "Escape"]);
  await until(`the dialog for "${label}" to close`, async () => !xWindows().includes(dialog), 5000);
}

async function startApp() {
  session = (
    await wd("POST", "/session", {
      capabilities: { alwaysMatch: { "tauri:options": { application: app } } },
    })
  ).sessionId;
  // Collect console errors from here on. The first load is checked through
  // the page itself: an error state fails the run.
  // shortcut: errors before this hook are not collected, add an init script when tauri-driver supports one
  await run(`
    window.__smokeErrors = [];
    const keep = (kind, value) => window.__smokeErrors.push(kind + ": " + String(value));
    const original = console.error;
    console.error = (...args) => { keep("console.error", args.join(" ")); original(...args); };
    window.addEventListener("error", (event) => keep("error", event.message));
    window.addEventListener("unhandledrejection", (event) => keep("unhandledrejection", event.reason));
  `);
}

async function main() {
  step = "start the app";
  await startApp();

  step = "first launch";
  await until("the first-run guidance", async () => {
    const text = await bodyText();
    if (text.includes("Couldn't start") || text.includes("Local service unavailable")) {
      throw new Error("the first launch shows an error");
    }
    return text.includes("Set up Monsquaz Swap");
  }, 30000);
  await screenshot("01-first-launch");
  await assertHealthy("first launch");

  step = "every view";
  for (const view of ["Setup", "Participants", "Schedule", "Reveal", "Audit log", "Settings", "Mission control"]) {
    await click(view);
    await sleep(600);
    await assertHealthy(`view ${view}`);
    await screenshot(`02-view-${view.toLowerCase().replace(/ /g, "-")}`);
  }

  step = "sidebar while the page scrolls";
  await assertSidebarStays("mission control");
  await screenshot("02b-sidebar-at-the-bottom");

  step = "connect the bot";
  await click("Connect the bot");
  await until("the bot dialog", async () =>
    run(`const dialog = document.querySelector("[role=dialog]");
         return dialog && dialog.textContent.includes("Connect the Discord bot") &&
           dialog.textContent.includes("Open the Discord Developer Portal");`),
  );
  await assertNoOpaqueId("bot dialog");
  await screenshot("03-bot-dialog");
  await click("Cancel");
  await assertHealthy("bot dialog");

  step = "choose the backup folder";
  await click("Settings");
  await expectNativeDialog("Choose folder");
  await assertHealthy("backup folder");

  step = "create an event with the defaults";
  await click("Setup");
  const name = await until("the event name field", async () =>
    (await run(`return document.querySelector("#event-name");`))?.[ELEMENT] ?? null,
  );
  await wd("POST", `/session/${session}/element/${name}/value`, { text: "Smoke test" });
  for (let index = 0; index < 6; index += 1) {
    const done = await run(
      `return [...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Create event");`,
    );
    if (done) {
      break;
    }
    await click("Continue");
  }
  step = "create event";
  const actionAt = Date.now();
  await click("Create event");
  step = "success toast";
  await until("the success toast", async () =>
    run(`const toast = document.querySelector(".toast");
         return toast && !toast.textContent.startsWith("Could not") ? toast.textContent : null;`),
    5000,
  );
  await until("the success toast to leave", async () =>
    run(`return document.querySelector(".toast") === null;`),
    Math.max(1000, 7000 - (Date.now() - actionAt)),
  );
  await until("the new event", async () => !(await bodyText()).includes("Set up Monsquaz Swap"));
  await assertHealthy("create event");
  await screenshot("04-event-created");

  step = "setup with an existing event";
  await click("Setup");
  await sleep(600);
  if ((await bodyText()).includes("Set up Monsquaz Swap")) {
    console.log("app smoke: skipped the setup check: no event exists");
  } else {
    const problem = await run(`
      const create = [...document.querySelectorAll("button")]
        .find((button) => button.offsetParent !== null && button.textContent.trim() === "Create event");
      if (!create) return "";
      const warns = /current event is unchanged/i.test(document.body.innerText);
      const saves = [...document.querySelectorAll("button")]
        .some((button) => button.textContent.trim() === "Save changes");
      return warns || saves ? "" : "a bare Create event primary with no warning";
    `);
    if (problem) {
      throw new Error(`setup with an existing event: ${problem}`);
    }
    await assertHealthy("setup with an event");
    await screenshot("04b-setup-with-an-event");
  }

  step = "upload the starter pack";
  await click("Mission control");
  await expectNativeDialog("Upload the starter pack…");
  await assertHealthy("starter pack");
  await screenshot("05-after-pack-dialog");

  step = "restart";
  await wd("DELETE", `/session/${session}`);
  session = "";
  await sleep(1000);
  await startApp();
  await until("the event after a restart", async () => (await bodyText()).includes("Smoke test"), 30000);
  await assertHealthy("restart");
  await screenshot("06-after-restart");

  console.log("app smoke: ok");
}

try {
  await main();
} catch (error) {
  console.error(`app smoke failed at "${step}": ${error.message}`);
  if (session) {
    await screenshot("failure");
    const text = await bodyText().catch(() => "");
    console.error(`page text:\n${text.slice(0, 1500)}`);
  }
  process.exitCode = 1;
} finally {
  if (session) {
    await wd("DELETE", `/session/${session}`).catch(() => {});
  }
}
