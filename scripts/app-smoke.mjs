#!/usr/bin/env node
// Drive the built Tauri app through tauri-driver (WebDriver). Not the browser
// demo and not mocks. scripts/app-smoke.sh (Linux) and scripts/app-smoke.ps1
// (Windows) start the display, the driver, and clean data folders, then run
// this file. The checks are the automated part of the basic sanity pass in
// ai-rules/WORKFLOW.md.
//
// The WebDriver steps are the same on both platforms. Only the native window
// list differs: xdotool on Linux, PowerShell on Windows.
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
           // The nav keeps a wide and a short label; the wide one names it.
           node.querySelector(".nav-item__label--wide")?.textContent ??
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

const IS_WINDOWS = process.platform === "win32";

/** Visible top-level windows with a name: [{ id, name }]. Empty on failure. */
function nativeWindows() {
  if (IS_WINDOWS) {
    try {
      // WebView2 has no window automation like xdotool. The process list gives
      // the same answer: one entry per visible top-level window.
      const script =
        'Get-Process | Where-Object { $_.MainWindowTitle } | ' +
        'ForEach-Object { "{0}`t{1}" -f $_.Id, $_.MainWindowTitle }';
      return execFileSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], {
        encoding: "utf8",
      })
        .split(/\r?\n/)
        .filter(Boolean)
        .map((line) => {
          const [id, ...rest] = line.split("\t");
          return { id, name: rest.join("\t").trim() };
        });
    } catch {
      return [];
    }
  }
  try {
    return execFileSync("xdotool", ["search", "--onlyvisible", "--name", "."], {
      encoding: "utf8",
    })
      .split("\n")
      .filter(Boolean)
      .map((id) => {
        let name = "";
        try {
          name = execFileSync("xdotool", ["getwindowname", id], { encoding: "utf8" }).trim();
        } catch {}
        return { id, name };
      });
  } catch {
    return [];
  }
}

/** Press a button and require a native file dialog. Then close it. */
async function expectNativeDialog(label) {
  if (IS_WINDOWS) {
    // shortcut: no window automation on Windows, add when WebView2 exposes a window list or tauri-driver can dismiss native dialogs
    console.log("  skipped: native dialog check (no window automation on Windows)");
    return;
  }
  const before = new Set(nativeWindows().map((window) => window.id));
  await click(label);
  const dialog = await until(`a native dialog after "${label}"`, async () => {
    const fresh = nativeWindows().filter((window) => !before.has(window.id));
    return fresh.find((window) => window.name !== "Monsquaz Swap") ?? null;
  }, 10000);
  console.log(`  native dialog "${dialog.name}" opened for "${label}"`);
  execFileSync("xdotool", ["windowfocus", "--sync", dialog.id, "key", "Escape"]);
  await until(
    `the dialog for "${label}" to close`,
    async () => !nativeWindows().some((window) => window.id === dialog.id),
    5000,
  );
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

  step = "audio previews";
  await click("Settings");
  const audioCard = await until("the audio preview card", async () => {
    const text = await bodyText();
    const index = text.indexOf("Audio previews");
    return index >= 0 ? text.slice(index, index + 500) : null;
  });
  if (process.env.MSW_SMOKE_SIDECAR === "1") {
    if (!audioCard.includes("Bundled")) {
      throw new Error(
        `the packaged openmpt123 sidecar is not reported as bundled:\n${audioCard}`,
      );
    }
  } else if (
    !audioCard.includes("Off") ||
    !audioCard.includes("Install openmpt123 (or use the bundled copy) for preview")
  ) {
    throw new Error(`the missing openmpt123 state is not reported:\n${audioCard}`);
  }
  await assertHealthy("audio previews");
  await screenshot("07-audio-previews");

  step = "connect the bot";
  await click("Settings");
  await click("Add bot key");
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

  step = "the setup gate holds on a clean profile";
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
    // MSW-164: create is name -> Review settings -> Review. Older builds had a
    // "Use the defaults" button, so accept it and the Continue name too.
    const primary = await run(
      `const labels = ["Review settings", "Use the defaults", "Continue"];
       const button = [...document.querySelectorAll("button")]
         .find((b) => labels.includes(b.textContent.trim()) && !b.disabled);
       return button ? button.textContent.trim() : null;`,
    );
    if (!primary) {
      break;
    }
    await click(primary);
  }
  // MSW-222: an event needs a connected bot, so the primary stays disabled
  // and the page names the reason. Nothing is created on a clean profile.
  // (chore/hygiene's create-event flow predates this gate; the toast-leaving
  // rule it checked lives in ui/src/Toast.test.tsx.)
  const gate = await run(
    `const button = [...document.querySelectorAll("button")]
       .find((b) => b.textContent.trim() === "Create event");
     const reason = document.getElementById("wizard-blocker");
     return { disabled: Boolean(button && button.disabled), reason: reason?.textContent ?? "" };`,
  );
  if (!gate.disabled) {
    throw new Error("the setup gate: Create event is enabled without a bot");
  }
  if (!gate.reason.includes("Connect the bot")) {
    throw new Error(`the setup gate: the reason is "${gate.reason}"`);
  }
  await assertHealthy("setup gate");
  await screenshot("04-setup-gate");

  step = "restart";
  await wd("DELETE", `/session/${session}`);
  session = "";
  await sleep(1000);
  await startApp();
  await until("the first-run page after a restart", async () =>
    (await bodyText()).includes("Set up Monsquaz Swap"),
  );
  await assertHealthy("restart");
  await screenshot("05-after-restart");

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
