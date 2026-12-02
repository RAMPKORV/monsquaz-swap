// Round 3 playtest (MSW-251): the join asks nothing, the pack names a
// computer and a tracker, and a phone gets one reminder that says when quiet
// hours deferred it. Drives the real bot, engine, and Discord simulator.
//
// The DMs are the review artifact: target/playtests/r3/join-copy/dms.txt.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, bridgeValue, type Bridge } from "../support";
import { advance, dms, shot, shotsDir } from "../playtest";

// The bridge scenario creates this event name.
const EVENT = "Participant components";
const PEOPLE = ["mira", "jonas", "selma", "theo", "ines"];

async function participant(
  bridge: Bridge,
  action: "join" | "seed" | "claim",
  user: string,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/participant", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action, user }),
  });
}

async function waitFor(
  label: string,
  read: () => Promise<string | undefined>,
  timeoutMs = 20_000,
): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  let last: string | undefined;
  while (Date.now() < deadline) {
    last = await read();
    if (last !== undefined) {
      return last;
    }
    await new Promise((done) => setTimeout(done, 50));
  }
  throw new Error(`timed out waiting for ${label}; last ${JSON.stringify(last)}`);
}

test("the join, pack, and reminder copy a phone participant reads", async ({ page, bridge }) => {
  const dir = shotsDir("r3", "join-copy");
  const created = (await bridgeValue(bridge, "/api/control/scenario", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ step: "create" }),
  })) as { eventId: string };
  expect(created.eventId).toBeTruthy();

  for (const user of PEOPLE) {
    await participant(bridge, "join", user);
    await participant(bridge, "seed", user);
  }
  // The intake worker stores the seed files. Wait until the roster is whole,
  // or the roster lock sees a partial roster and plans too few rounds.
  await waitFor(
    "the seeded roster",
    async () => {
      const counts = (await bridgeValue(bridge, "/api/control/state")) as {
        participants: number;
        tracks: number;
      };
      return counts.participants === PEOPLE.length && counts.tracks === PEOPLE.length
        ? `${counts.participants}/${counts.tracks}`
        : undefined;
    },
    120_000,
  );
  const joinDm = await waitFor("the join DM", async () =>
    (await dms(bridge, "mira")).find((text) => text.includes("You're in.")),
  );
  const pack = await waitFor("the starter pack", async () =>
    (await dms(bridge, "mira")).find((text) => text.includes("Starter pack")),
  );

  // The join asks for no count and offers one control.
  expect(joinDm).toContain(
    "You will edit up to 3 tracks. You can change that until joining closes.",
  );
  expect(joinDm).not.toContain("How many tracks");
  expect(joinDm).not.toContain("lowest is");
  // The pack gives a phone the two facts it needs and keeps three steps.
  expect(pack).toContain("Use a computer with a tracker (free: OpenMPT).");
  expect(pack).toContain("A tracker is a music app that edits these files.");
  expect(pack).toMatch(/\n1\. .+\n2\. .+\n3\. .+/);
  expect(pack).not.toContain("4.");

  // Start the event, claim one track, and drive the clock to the reminders.
  await bridgeValue(bridge, "/api/control/scenario", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ step: "start" }),
  });
  await participant(bridge, "claim", "mira");
  // The file caption names the turn; the card owns the deadline.
  await waitFor("mira's claimed file", async () =>
    (await dms(bridge, "mira")).find((text) => text.includes("Your turn")),
  );
  const card = await waitFor("mira's track card", async () =>
    (await dms(bridge, "mira")).find((text) => text.includes("Your track") && text.includes("<t:")),
  );
  const due = Number(card.match(/<t:(\d+):f>/)?.[1]);
  expect(due).toBeGreaterThan(0);

  const state = (await bridgeValue(bridge, "/api/control/state")) as {
    participants: number;
  };
  expect(state.participants).toBe(PEOPLE.length);

  // The default round window is 24 hours. Go past 50%, then past 95%: quiet
  // hours may hold both steps and then send only the latest, once. A late
  // tick never sends two steps in the same minute.
  await advance(bridge, 13 * 60);
  await waitFor("the 50% reminder", async () =>
    (await dms(bridge, "mira")).find((text) => text.includes("50% of your time is gone")),
  );
  // 22:53 in the clock; the 80% and 95% steps fall inside quiet hours.
  await advance(bridge, 10 * 60);
  await new Promise((done) => setTimeout(done, 2000));
  // Quiet hours end before the deadline.
  await advance(bridge, 30);

  // The deadline worker runs on its own short loop; wait for it to tick.
  const steps = await waitFor("the quiet-hours reminder", async () => {
    const found = (await dms(bridge, "mira")).filter((text) =>
      text.includes("of your time is gone"),
    );
    return found.some((text) => text.includes("95%")) ? found : undefined;
  });
  const messages = await dms(bridge, "mira");
  for (const text of steps) {
    expect(text.startsWith(`${EVENT}: `), text).toBe(true);
  }
  const deferred = steps.filter((text) =>
    text.includes("Your quiet hours deferred this reminder."),
  );
  // The quiet hours held the 80% and 95% steps. One message arrives, the
  // latest step, and it says why. The 50% step before quiet is one message.
  expect(deferred).toHaveLength(1);
  expect(deferred[0]).toContain("95%");
  expect(steps.some((text) => text.includes("80% of your time"))).toBe(false);
  // Every participant DM names the event.
  for (const text of messages) {
    expect(text.startsWith(`${EVENT}: `), text).toBe(true);
  }

  writeFileSync(
    join(dir, "dms.txt"),
    `# join\n\n${joinDm}\n\n# pack\n\n${pack}\n\n# reminders\n\n${steps.join("\n\n")}\n`,
    "utf8",
  );
  await shot(page, dir, 1, "join-pack-reminder");
});
