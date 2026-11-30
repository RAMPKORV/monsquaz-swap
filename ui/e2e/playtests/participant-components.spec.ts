// Participant component playtest.
//
// Drives the real bot, engine, and Discord simulator through the bridge and
// captures the copy a person reads at each step: join, claim cap, offer,
// skip, extension, and status. The DM text is the review artifact.
import { mkdirSync, writeFileSync } from "node:fs";
import { expect, test, bridgeValue, type Bridge } from "../support";

type Button = { customId: string; label: string };
type Select = {
  customId: string;
  options: { label: string; value: string }[];
};
type Dm = { content: string; buttons: Button[]; selects: Select[] };

const ACTIVE = ["mira", "jonas", "selma", "theo", "ines"];

/// Every message the bot sent to one person, oldest first.
async function dms(bridge: Bridge, user: string): Promise<Dm[]> {
  return (await bridgeValue(
    bridge,
    `/api/control/dm?user=${encodeURIComponent(user)}`,
  )) as Dm[];
}

async function interaction(
  bridge: Bridge,
  body: Record<string, unknown>,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/interaction", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

async function command(
  bridge: Bridge,
  user: string,
  name: string,
): Promise<void> {
  await interaction(bridge, { kind: "command", user, name });
}

async function seed(bridge: Bridge, user: string): Promise<void> {
  await bridgeValue(bridge, "/api/control/participant", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "seed", user }),
  });
}

async function waitFor<T>(
  label: string,
  read: () => Promise<T | undefined>,
  timeoutMs = 20_000,
): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  let last: T | undefined;
  while (Date.now() < deadline) {
    last = await read();
    if (last !== undefined) {
      return last;
    }
    await new Promise((done) => setTimeout(done, 50));
  }
  throw new Error(`timed out waiting for ${label}; last ${JSON.stringify(last)}`);
}

function offer(dms: Dm[]): Dm | undefined {
  return [...dms].reverse().find((dm) => dm.content.includes("is available."));
}

function button(message: Dm, label: string): Button | undefined {
  return message.buttons.find((candidate) => candidate.label === label);
}

async function click(
  bridge: Bridge,
  user: string,
  label: string,
  match: (dm: Dm) => boolean,
): Promise<Dm> {
  const message = await waitFor(`${user}'s ${label} button`, async () =>
    [...(await dms(bridge, user))].reverse().find((dm) => match(dm) && button(dm, label)),
  );
  const target = button(message, label);
  expect(target, `${label} on ${message.content}`).toBeTruthy();
  await interaction(bridge, {
    kind: "button",
    user,
    custom_id: target!.customId,
  });
  return message;
}

test("join, limit, offer, skip, extension and status use native components", async ({
  bridge,
}) => {
  const copy: string[] = [];
  const record = (label: string, value: string) => {
    copy.push(`${label}\n${value}\n`);
  };

  let eventId = "";
  const created = (await bridgeValue(bridge, "/api/control/scenario", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ step: "create" }),
  })) as { eventId: string };
  eventId = created.eventId;
  expect(eventId).toBeTruthy();

  // Join asks nothing and keeps the maximum by default.
  for (const user of ACTIVE) {
    await command(bridge, user, "join");
    await seed(bridge, user);
  }
  const join = await waitFor("the join DM", async () =>
    (await dms(bridge, "mira")).find((dm) =>
      dm.content.startsWith("You're in. Your starter pack arrives in this chat"),
    ),
  );
  record("join", join.content);
  expect(join.content).toContain("one tracker module (up to 20 MiB)");
  expect(join.content).toContain("You will edit up to 20 tracks; want fewer?");
  expect(join.buttons.map((candidate) => candidate.label)).toEqual([
    "Keep maximum",
    "Set a lower limit",
  ]);

  // The lower limit is a string select for a wide range, with Other.
  await click(bridge, "mira", "Set a lower limit", (dm) =>
    dm.content.startsWith("You're in."),
  );
  const picker = await waitFor("the claim cap picker", async () =>
    (await dms(bridge, "mira")).find(
      (dm) => dm.selects.length > 0 && dm.content.includes("How many tracks"),
    ),
  );
  record("claim cap picker", picker.content);
  // A strict 3-round event: the smallest claim cap is 3.
  expect(picker.selects[0].options.map((option) => option.label)).toEqual(
    Array.from({ length: 18 }, (_, index) => String(3 + index)),
  );
  expect(picker.buttons.map((candidate) => candidate.label)).toEqual([
    "Other number…",
  ]);
  await interaction(bridge, {
    kind: "select",
    user: "mira",
    custom_id: picker.selects[0].customId,
    values: ["6"],
  });
  const saved = await waitFor("the claim cap confirmation", async () =>
    (await dms(bridge, "mira")).find((dm) =>
      dm.content.includes("You will edit at most 6 tracks."),
    ),
  );
  record("claim cap saved", saved.content);

  // Before the signups close, status offers both changes.
  await command(bridge, "mira", "status");
  const beforeStart = await waitFor("the signup status DM", async () =>
    (await dms(bridge, "mira")).find((dm) =>
      dm.content.startsWith("You have edited"),
    ),
  );
  expect(beforeStart.buttons.map((candidate) => candidate.label)).toEqual([
    "Change limit",
    "Change timezone",
  ]);

  // Start the event: every participant receives an offer.
  await bridgeValue(bridge, "/api/control/scenario", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ step: "start" }),
  });
  const firstOffer = await waitFor("mira's offer", async () =>
    offer(await dms(bridge, "mira")),
  );
  record("offer", firstOffer.content);
  expect(firstOffer.content).toContain(
    "Skip removes this track from your turn and counts as seen: you never get it again.",
  );
  expect(firstOffer.buttons.map((candidate) => candidate.label)).toEqual([
    "Claim",
    "Skip",
    "Leave event",
  ]);

  // Skip states the cost and gives the receipt.
  await click(bridge, "mira", "Skip", (dm) => offer([dm]) !== undefined);
  const skipped = await waitFor("the skip receipt", async () =>
    (await dms(bridge, "mira")).find((dm) =>
      dm.content.startsWith("You skipped track"),
    ),
  );
  record("skip receipt", skipped.content);

  // A claim enables the extension reminder. Its button edits the reminder.
  const jonasOffer = await waitFor("jonas's offer", async () =>
    offer(await dms(bridge, "jonas")),
  );
  await click(bridge, "jonas", "Claim", (dm) => dm.content === jonasOffer.content);
  await waitFor("jonas's claimed file", async () =>
    (await dms(bridge, "jonas")).find((dm) =>
      dm.content.startsWith("Track ") && dm.content.includes("Your turn"),
    ),
  );
  const before = (await dms(bridge, "jonas")).length;
  await bridgeValue(bridge, "/api/control/clock", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ seconds: 12 * 60 * 60 }),
  });
  const reminder = await waitFor("the progress reminder", async () =>
    (await dms(bridge, "jonas")).find(
      (dm) => dm.content.includes("of your time is gone") && button(dm, "1 more hour"),
    ),
  );
  record("extension reminder", reminder.content);
  expect(reminder.buttons.map((candidate) => candidate.label)).toContain(
    "6 more hours",
  );
  await interaction(bridge, {
    kind: "button",
    user: "jonas",
    custom_id: button(reminder, "1 more hour")!.customId,
  });
  const extended = await waitFor("the edited reminder", async () =>
    (await dms(bridge, "jonas")).find((dm) =>
      dm.content.includes("1 more hour. Due"),
    ),
  );
  record("extension confirmation", extended.content);
  const after = (await dms(bridge, "jonas")).length;
  expect(after).toBeLessThanOrEqual(before + 2); // the reminder was added once
  // The reminder message was edited in place, not replaced by a new one.
  expect(
    (await dms(bridge, "jonas")).filter((dm) =>
      dm.content.includes("of your time is gone"),
    ),
  ).toHaveLength(0);

  // The second status command edits the first status message.
  await command(bridge, "mira", "status");
  const status = await waitFor("the edited status DM", async () =>
    [...(await dms(bridge, "mira"))].reverse().find(
      (dm) =>
        dm.content.startsWith("You have edited") && dm.buttons.length === 1,
    ),
  );
  record("status", status.content);
  // The signups are closed, so the claim cap is fixed.
  expect(status.buttons.map((candidate) => candidate.label)).toEqual([
    "Change timezone",
  ]);
  const beforeStatus = (await dms(bridge, "mira")).length;
  await command(bridge, "mira", "status");
  await new Promise((done) => setTimeout(done, 300));
  const afterStatus = (await dms(bridge, "mira")).length;
  expect(afterStatus).toBe(beforeStatus);

  // Keep the captured copy for the design review.
  mkdirSync("../target/e2e", { recursive: true });
  writeFileSync(
    "../target/e2e/participant-components-copy.txt",
    copy.join("\n"),
    "utf8",
  );
  await test.info().attach("participant-components-copy", {
    body: copy.join("\n"),
    contentType: "text/plain",
  });
});
