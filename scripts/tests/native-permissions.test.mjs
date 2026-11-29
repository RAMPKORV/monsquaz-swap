// Every Tauri plugin function that the UI calls must be allowed by the main
// window capability. A missing permission makes the call fail only in the
// installed app: the browser demo and the UI tests never reach Tauri. The
// starter pack button did nothing in v0.2.0 for this reason (MSW-180).
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";

const root = path.resolve(import.meta.dirname, "../..");

// Plugin function -> the permissions that allow it. A function that is not
// listed fails the test, so a new call needs a deliberate entry here.
const REQUIRED = {
  "plugin-dialog": {
    open: ["dialog:allow-open", "dialog:default"],
    save: ["dialog:allow-save", "dialog:default"],
    message: ["dialog:allow-message", "dialog:default"],
    ask: ["dialog:allow-ask", "dialog:default"],
    confirm: ["dialog:allow-confirm", "dialog:default"],
  },
  "plugin-notification": {
    sendNotification: ["notification:default", "notification:allow-notify"],
    isPermissionGranted: [
      "notification:default",
      "notification:allow-is-permission-granted",
    ],
    requestPermission: [
      "notification:default",
      "notification:allow-request-permission",
    ],
  },
  "plugin-opener": {
    openUrl: ["opener:allow-open-url", "opener:default"],
    openPath: ["opener:allow-open-path"],
    revealItemInDir: ["opener:allow-reveal-item-in-dir", "opener:default"],
  },
};

function sourceFiles(directory) {
  const files = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "node_modules" && entry.name !== "dist") {
        files.push(...sourceFiles(full));
      }
    } else if (/\.(ts|tsx)$/.test(entry.name) && !/\.test\./.test(entry.name)) {
      files.push(full);
    }
  }
  return files;
}

export function pluginCalls(files) {
  const calls = [];
  const pattern =
    /import\s*\{([^}]*)\}\s*from\s*["']@tauri-apps\/(plugin-[a-z-]+)["']/g;
  for (const file of files) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(pattern)) {
      for (const raw of match[1].split(",")) {
        const name = raw.trim().split(/\s+as\s+/)[0].replace(/^type\s+/, "");
        if (name && !/^[A-Z]/.test(name)) {
          calls.push({ file: path.relative(root, file), plugin: match[2], name });
        }
      }
    }
  }
  return calls;
}

export function grantedPermissions(capability) {
  return new Set(
    capability.permissions.map((entry) =>
      typeof entry === "string" ? entry : entry.identifier,
    ),
  );
}

export function missingPermissions(calls, granted) {
  const problems = [];
  for (const call of calls) {
    const options = REQUIRED[call.plugin]?.[call.name];
    if (!options) {
      problems.push(
        `${call.file}: ${call.plugin}.${call.name} has no entry in REQUIRED`,
      );
    } else if (!options.some((permission) => granted.has(permission))) {
      problems.push(
        `${call.file}: ${call.plugin}.${call.name} needs one of ${options.join(", ")}`,
      );
    }
  }
  return problems;
}

test("every plugin call in the UI is allowed by the main capability", () => {
  const capability = JSON.parse(
    fs.readFileSync(path.join(root, "src-tauri/capabilities/default.json"), "utf8"),
  );
  const calls = pluginCalls(sourceFiles(path.join(root, "ui/src")));
  assert.ok(calls.length > 0, "the scan found no plugin calls");
  assert.deepEqual(missingPermissions(calls, grantedPermissions(capability)), []);
});

test("a call without its permission is reported", () => {
  const problems = missingPermissions(
    [{ file: "x.tsx", plugin: "plugin-dialog", name: "open" }],
    new Set(["core:default"]),
  );
  assert.equal(problems.length, 1);
  assert.match(problems[0], /dialog:allow-open/);
});

test("an unknown plugin call is reported", () => {
  const problems = missingPermissions(
    [{ file: "x.tsx", plugin: "plugin-fs", name: "readFile" }],
    new Set(["fs:default"]),
  );
  assert.match(problems[0], /no entry in REQUIRED/);
});

// openUrl needs a URL scope too: a URL outside the scope fails only in the
// installed app. Every https literal in a file that imports the opener must
// match an allowed URL pattern.
export function openerUrls(files) {
  const urls = [];
  for (const file of files) {
    const text = fs.readFileSync(file, "utf8");
    if (!/from\s*["']@tauri-apps\/plugin-opener["']/.test(text)) {
      continue;
    }
    for (const match of text.matchAll(/["'`](https:\/\/[^"'`\s$]+)["'`]/g)) {
      urls.push({ file: path.relative(root, file), url: match[1] });
    }
  }
  return urls;
}

export function urlAllowed(url, patterns) {
  return patterns.some((pattern) =>
    new RegExp(
      `^${pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`,
    ).test(url),
  );
}

test("every URL the UI opens is in the opener scope", () => {
  const capability = JSON.parse(
    fs.readFileSync(path.join(root, "src-tauri/capabilities/default.json"), "utf8"),
  );
  const patterns = capability.permissions
    .filter((entry) => entry.identifier === "opener:allow-open-url")
    .flatMap((entry) => entry.allow.map((rule) => rule.url));
  const urls = openerUrls(sourceFiles(path.join(root, "ui/src")));
  assert.ok(
    urls.some(({ url }) => url.includes("/issues/new")),
    "the scan did not find the report link",
  );
  assert.deepEqual(
    urls.filter(({ url }) => !urlAllowed(url, patterns)),
    [],
  );
  assert.ok(urlAllowed("https://github.com/RAMPKORV/monsquaz-swap/issues/new?title=x", patterns));
  assert.ok(!urlAllowed("https://github.com/RAMPKORV/other/issues/new", patterns));
});
