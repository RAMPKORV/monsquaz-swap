// Round 3 playtest (MSW-251): the join asks nothing, the pack names a
// computer and a tracker, and a phone gets the latest reminder step once.
// Drives the real bot, engine, and Discord simulator.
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
  timeoutMs = 60_000,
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

  // The join asks for no count. A strict event with fixed rounds has
  // nothing to change, so the DM says the host sets the number.
  expect(joinDm).toContain("You will edit up to 3 tracks. The host sets this number.");
  expect(joinDm).not.toContain("How many tracks");
  expect(joinDm).not.toContain("lowest is");
  // The pack gives a phone the two facts it needs and keeps three steps.
  expect(pack).toContain("Use a tracker such as OpenMPT (free, openmpt.org).");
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
    (await dms(bridge, "mira")).find((text) => text.includes("Your Round 2 track. Edit")),
  );
  const card = await waitFor("mira's track card", async () =>
    (await dms(bridge, "mira")).find(
      (text) => text.includes("Your Round 2 track is due") && text.includes("<t:"),
    ),
  );
  const due = Number(card.match(/<t:(\d+):[fF]>/)?.[1]);
  expect(due).toBeGreaterThan(0);

  const state = (await bridgeValue(bridge, "/api/control/state")) as {
    participants: number;
  };
  expect(state.participants).toBe(PEOPLE.length);

  // The default round window is 24 hours. Go past 50%: one reminder. Then
  // jump past 80% and 95% in one step: a phone gets the latest step once,
  // not a burst of stale ones (MSW-251). D-117 removed quiet hours.
  const reminders = async () =>
    (await dms(bridge, "mira")).filter((text) => text.includes("Send your edited file here."));
  await advance(bridge, 13 * 60);
  await waitFor("the 50% reminder", async () =>
    (await reminders()).length === 1 ? "1" : undefined,
  );
  await advance(bridge, 10 * 60);
  // The deadline worker runs on its own short loop; wait for it to tick.
  await waitFor("the 95% reminder", async () =>
    (await reminders()).length >= 2 ? "2" : undefined,
  );
  await new Promise((done) => setTimeout(done, 2000));
  const steps = await reminders();
  expect(steps).toHaveLength(2);
  for (const text of steps) {
    expect(text).toContain(`<t:${due}:F>`);
    expect(text).not.toContain("quiet hours");
  }
  // Every participant DM names the event.
  for (const text of await dms(bridge, "mira")) {
    expect(text.startsWith(`${EVENT}: `), text).toBe(true);
  }

  writeFileSync(
    join(dir, "dms.txt"),
    `# join\n\n${joinDm}\n\n# pack\n\n${pack}\n\n# reminders\n\n${steps.join("\n\n")}\n`,
    "utf8",
  );
  await shot(page, dir, 1, "join-pack-reminder");
});
