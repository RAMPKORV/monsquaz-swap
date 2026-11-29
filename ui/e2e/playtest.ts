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
import type { Bridge } from "./support";
import type { Page } from "@playwright/test";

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
