// Shared playtest harness: run a whole event against the real UI and the
// Discord simulator, take a picture of every step, and read every message a
// participant receives. Written for the UX playtest waves (2026-11-29).
//
// Build a spec on the `test` fixture in ./support.ts (bridge + page), then use
// the helpers here. Screenshots land in
//   target/playtests/<wave>/<persona>/NN-step.png
// and the participant messages come back as plain strings, exactly as the
// simulator would have delivered them.
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, type Page } from "@playwright/test";
import { bridgeToken, bridgeValue, control, type Bridge } from "./support";

export const repoRoot = resolve(import.meta.dirname, "../..");

/** The roster the simulator knows, with the ids it uses for each person. */
export const PEOPLE = [
  "mira",
  "jonas",
  "selma",
  "theo",
  "ines",
  "ada",
  "rune",
] as const;

export function shotsDir(wave: string, persona: string): string {
  const dir = join(repoRoot, "target/playtests", wave, persona);
  mkdirSync(dir, { recursive: true });
  return dir;
}

/** Screenshot the whole page, numbered so the order survives. */
export async function shot(
  page: Page,
  dir: string,
  step: number,
  name: string,
): Promise<string> {
  const file = join(
    dir,
    `${String(step).padStart(2, "0")}-${name.replace(/[^a-z0-9-]+/gi, "-").toLowerCase()}.png`,
  );
  await page.screenshot({ path: file, fullPage: true });
  return file;
}

async function bridgeJson<T>(
  bridge: Bridge,
  path: string,
  body?: unknown,
): Promise<T> {
  const response = await fetch(`${bridge.url}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const payload = (await response.json()) as { value?: T; error?: string };
  if (!response.ok || payload.error) {
    throw new Error(`${path}: ${payload.error ?? response.statusText}`);
  }
  return payload.value as T;
}

/** Every message the bot has sent to one participant, oldest first. */
export async function dms(bridge: Bridge, user: string): Promise<string[]> {
  return bridgeJson<string[]>(
    bridge,
    `/api/control/messages?user=${encodeURIComponent(user)}`,
  );
}

/** The event counts the host sees. */
export async function state(
  bridge: Bridge,
): Promise<{ participants: number; tracks: number }> {
  return bridgeJson<{ participants: number; tracks: number }>(
    bridge,
    "/api/control/state",
  );
}

/** Act as a participant, as Discord would have delivered it. */
export async function act(
  bridge: Bridge,
  user: string,
  action: "join" | "seed" | "claim" | "submit" | "skip" | "pause" | "resume",
): Promise<void> {
  await bridgeJson(bridge, "/api/control/participant", { user, action });
}

/** Move the simulated clock forward, in minutes. */
export async function advance(bridge: Bridge, minutes: number): Promise<void> {
  await bridgeJson(bridge, "/api/control/clock", { seconds: minutes * 60 });
}

/** Write every participant's feed to one readable text file. */
export async function transcript(
  bridge: Bridge,
  users: readonly string[],
  file: string,
): Promise<void> {
  const blocks: string[] = [];
  for (const user of users) {
    const messages = await dms(bridge, user);
    blocks.push(`# ${user}\n\n${messages.join("\n\n---\n\n")}\n`);
  }
  writeFileSync(file, blocks.join("\n\n===\n\n"), "utf8");
}

export { control, waitAssignment, waitEvent } from "./support";

export const HOST_PEOPLE = ["mira", "jonas", "selma", "theo"] as const;

/** Settings -> a connected bot that uses the simulator. */
export async function openHost(page: Page, bridge: Bridge): Promise<void> {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot token" }).click();
  await expect(
    page.getByRole("heading", { name: "Connect the Discord bot" }),
  ).toBeVisible();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Validate token" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await page
    .locator("#bot-guild")
    .selectOption({ label: "Monsquaz Swap Test Guild" });
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();
}

/** Create a classic event in the setup wizard. */
export async function createClassicEvent(
  page: Page,
  name: string,
): Promise<void> {
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await page.locator("#event-name").fill(name);
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}

/** Upload the starter pack and open the seed round. */
export async function openSeedRound(page: Page): Promise<void> {
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open Round 1" }).click();
  await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();
}

/** Join and seed each named participant through the simulator. */
export async function seedPeople(
  bridge: Bridge,
  people: readonly string[] = HOST_PEOPLE,
): Promise<void> {
  for (const person of people) {
    await control(bridge, "join", person);
    await control(bridge, "seed", person);
  }
  await waitParticipantCount(bridge, people.length);
}

/** Lock the roster, generate and lock the schedule, return to mission control. */
export async function lockRosterAndPlan(page: Page): Promise<void> {
  await page.reload();
  await page
    .getByRole("button", { name: /^(Lock roster|Close seed (intake|round) and lock roster)$/ })
    .first()
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Seed round closed");
  await page.getByRole("button", { name: "Open schedule planner" }).click();
  await expect(
    page.getByRole("heading", { name: "Schedule planner" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Generate plan" }).click();
  await expect(
    page.getByRole("heading", { name: "Assignment matrix" }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Lock schedule", exact: true })
    .first()
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Lock schedule" })
    .click();
  await page.getByRole("button", { name: "Mission control" }).click();
  await expect(
    page.getByRole("button", { name: "Open Round 2" }),
  ).toBeVisible();
}

/** Open the first exchange round (Round 2 in the host copy). */
export async function openFirstExchange(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");
}

/** Block or allow the bot's direct messages to one participant. */
export async function blockDms(
  bridge: Bridge,
  user: string,
  blocked = true,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/dm", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, blocked }),
  });
}

export type FallbackMessage = { content: string; attachments: string[] };
export type FallbackThread = {
  id: string;
  name: string;
  messages: FallbackMessage[];
};

/** The private threads a participant can read, with the bot's posts. */
export async function fallbackThreads(
  bridge: Bridge,
  user: string,
): Promise<FallbackThread[]> {
  return (await bridgeValue(
    bridge,
    `/api/control/fallback?user=${encodeURIComponent(user)}`,
  )) as FallbackThread[];
}

/** Wait for a post in the participant's private fallback threads. */
export async function waitFallbackPost(
  bridge: Bridge,
  user: string,
  match: RegExp,
  timeoutMs = 20_000,
): Promise<FallbackMessage> {
  const deadline = Date.now() + timeoutMs;
  let last: FallbackMessage[] = [];
  while (Date.now() < deadline) {
    const messages = (await fallbackThreads(bridge, user)).flatMap(
      (thread) => thread.messages,
    );
    last = messages;
    const found = messages.find(
      (message) =>
        match.test(message.content) ||
        message.attachments.some((name) => match.test(name)),
    );
    if (found) {
      return found;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(
    `no fallback post for ${user} matched ${match}; got ${JSON.stringify(last)}`,
  );
}

/** Send a file that the event must refuse: `oversize` or `wrong_content`. */
export async function uploadRefusedFile(
  bridge: Bridge,
  user: string,
  kind: "oversize" | "wrong_content",
): Promise<void> {
  await bridgeValue(bridge, "/api/control/upload", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, kind }),
  });
}

/** Wait for the bot to send a DM with the given text. */
export async function waitDm(
  bridge: Bridge,
  user: string,
  match: RegExp,
  timeoutMs = 20_000,
): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  let last: string[] = [];
  while (Date.now() < deadline) {
    last = (await bridgeValue(
      bridge,
      `/api/control/messages?user=${encodeURIComponent(user)}`,
    )) as string[];
    const found = last.find((message) => match.test(message));
    if (found) {
      return found;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(
    `no DM to ${user} matched ${match}; got ${JSON.stringify(last)}`,
  );
}

/** Close every gateway socket, or let the bot connect and restart it. */
export async function setGateway(
  bridge: Bridge,
  online: boolean,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/gateway", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ online }),
  });
}

export type WriterStatus = {
  state: "free" | "own" | "foreign";
  machine: string | null;
  epoch: number;
};

export async function writerStatus(bridge: Bridge): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer")) as WriterStatus;
}

/** Make `second-computer` the writer, as that computer's claim does. */
export async function holdWriterLock(
  bridge: Bridge,
  machine = "second-computer",
): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "hold", machine }),
  })) as WriterStatus;
}

/** The host takes the writer role back. */
export async function takeOverWriter(bridge: Bridge): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "takeover" }),
  })) as WriterStatus;
}

/** Write a manual backup and return its id. */
export async function createBackup(bridge: Bridge): Promise<string> {
  const value = (await bridgeValue(bridge, "/api/control/backup", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "create" }),
  })) as { id: string };
  return value.id;
}

/** Restore a backup by id and stop the bot, as the host restore does. */
export async function restoreBackup(
  bridge: Bridge,
  id: string,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/backup", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "restore", id }),
  });
}

/** Move the shared test clock. */
export async function advanceClock(
  bridge: Bridge,
  seconds: number,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/clock", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ seconds }),
  });
}

/** Wait until the host audit log holds one entry with this action. */
export async function waitAuditAction(
  bridge: Bridge,
  action: string,
  timeoutMs = 20_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = (await bridgeValue(bridge, "/api/invoke", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ command: "host_audit_log", args: {} }),
    })) as Array<{ action: string }>;
    if (value.some((entry) => entry.action === action)) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(`no audit entry with the action ${action}`);
}

/** The event state, participant count, and clock. */
export async function eventState(bridge: Bridge): Promise<{
  event: { eventId: string; name: string; state: string } | null;
  participants: number;
  tracks: number;
  clock: number;
}> {
  return (await bridgeValue(bridge, "/api/control/state")) as {
    event: { eventId: string; name: string; state: string } | null;
    participants: number;
    tracks: number;
    clock: number;
  };
}

async function waitParticipantCount(
  bridge: Bridge,
  count: number,
  timeoutMs = 20_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const state = await eventState(bridge);
    if (state.participants >= count) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(`timed out waiting for ${count} participants`);
}
