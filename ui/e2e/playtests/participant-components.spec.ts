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
  return (await bridgeValue(bridge, `/api/control/dm?user=${encodeURIComponent(user)}`)) as Dm[];
}

async function interaction(bridge: Bridge, body: Record<string, unknown>): Promise<void> {
  await bridgeValue(bridge, "/api/control/interaction", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

async function command(bridge: Bridge, user: string, name: string): Promise<void> {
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
  return [...dms].reverse().find((dm) => dm.content.includes("A track for you."));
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

test("join, limit, offer, skip, extension and status use native components", async ({ bridge }) => {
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

  // Join asks nothing (MSW-251). The bridge event is strict with 3 fixed
  // rounds, so everyone edits 3 tracks and the DM offers no limit change.
  for (const user of ACTIVE) {
    await command(bridge, user, "join");
    await seed(bridge, user);
  }
  const join = await waitFor("the join DM", async () =>
    (await dms(bridge, "mira")).find(
      (dm) =>
        dm.content.includes("You're in.") &&
        dm.content.includes("Your starter pack is in a separate message in this chat"),
    ),
  );
  record("join", join.content);
  // D-087: a pack with one format names it; the default set keeps the general
  // wording. Either way the person learns the one file to send.
  expect(join.content).toMatch(
    /one track you made \(\.[a-z0-9]+, up to 20 MB\)|one tracker module \(up to 20 MB\)/,
  );
  expect(join.content).toContain("You will edit up to 3 tracks. The host sets this number.");
  expect(join.content).not.toContain("How many tracks");
  expect(join.buttons).toEqual([]);

  // Before the signups close, status offers no change: the cap is fixed and
  // D-117 removed the timezone picker.
  await command(bridge, "mira", "status");
  const beforeStart = await waitFor("the signup status DM", async () =>
    (await dms(bridge, "mira")).find((dm) => dm.content.includes("You have edited")),
  );
  expect(beforeStart.buttons.map((candidate) => candidate.label)).toEqual([]);

  // Start the event: every participant receives an offer.
  await bridgeValue(bridge, "/api/control/scenario", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ step: "start" }),
  });
  const firstOffer = await waitFor("mira's offer", async () => offer(await dms(bridge, "mira")));
  record("offer", firstOffer.content);
  // One line, one decision: no code and no rule in the offer.
  // In classic mode the claim deadline is the round deadline (MSW-114).
  expect(firstOffer.content).toMatch(
    /A track for you\. Claim it, edit it, and send it back by <t:\d+:F> \(<t:\d+:R>\)\.$/,
  );
  expect(firstOffer.content.toLowerCase()).not.toContain("seen");
  expect(firstOffer.buttons.map((candidate) => candidate.label)).toEqual([
    "Claim",
    "Skip",
    "What happens?",
    "Leave event",
  ]);

  // Skip states the cost and gives the receipt.
  await click(bridge, "mira", "Skip", (dm) => offer([dm]) !== undefined);
  const skipped = await waitFor("the skip receipt", async () =>
    (await dms(bridge, "mira")).find((dm) => dm.content.includes("You passed on this track.")),
  );
  record("skip receipt", skipped.content);

  // A claim enables the extension reminder. Its button edits the reminder.
  const jonasOffer = await waitFor("jonas's offer", async () => offer(await dms(bridge, "jonas")));
  await click(bridge, "jonas", "Claim", (dm) => dm.content === jonasOffer.content);
  await waitFor("jonas's claimed file", async () =>
    (await dms(bridge, "jonas")).find((dm) => dm.content.includes("Your Round 2 track. Edit")),
  );
  const trackCard = await waitFor("jonas's track card", async () =>
    (await dms(bridge, "jonas")).find((dm) => dm.content.includes("Your Round 2 track is due")),
  );
  record("track card", trackCard.content);
  expect(trackCard.content).toMatch(/Your Round 2 track is due <t:\d+:F> \(<t:\d+:R>\)\./);
  // D-107: Skip sits on the track card behind a confirm.
  expect(trackCard.buttons.map((candidate) => candidate.label)).toEqual([
    "Extend",
    "Pause offers",
    "Skip",
    "Leave event",
    "Name the track",
    "Step in",
  ]);
  const before = (await dms(bridge, "jonas")).length;
  await bridgeValue(bridge, "/api/control/clock", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ seconds: 12 * 60 * 60 }),
  });
  const reminder = await waitFor("the progress reminder", async () =>
    (await dms(bridge, "jonas")).find(
      (dm) => dm.content.includes("Send your edited file here.") && button(dm, "Extend"),
    ),
  );
  record("extension reminder", reminder.content);
  // Recovery sits on the message that creates the pressure.
  expect(reminder.buttons.map((candidate) => candidate.label)).toEqual(["Extend", "Leave event"]);

  // The command still works for people who use it.
  await command(bridge, "jonas", "extend");
  const hours = await waitFor("the extension hour buttons", async () =>
    [...(await dms(bridge, "jonas"))].reverse().find((dm) => button(dm, "1 more hour")),
  );
  await interaction(bridge, {
    kind: "button",
    user: "jonas",
    custom_id: button(hours, "1 more hour")!.customId,
  });
  // D-118: "Always ask the host" is the default, so the request waits for
  // the host and the deadline stays until they answer.
  const extended = await waitFor("the edited reminder", async () =>
    (await dms(bridge, "jonas")).find((dm) =>
      dm.content.includes("Your request for 1 more hour went to the host."),
    ),
  );
  record("extension request", extended.content);
  const after = (await dms(bridge, "jonas")).length;
  expect(after).toBeLessThanOrEqual(before + 2); // the hours prompt was added once
  // The hour prompt was edited in place, not replaced by a new one.
  expect(
    (await dms(bridge, "jonas")).filter((dm) => dm.content.includes("Pick how much more time")),
  ).toHaveLength(0);
  // The persistent card is still one message with the same deadline.
  expect(
    (await dms(bridge, "jonas")).filter((dm) =>
      dm.content.includes("Send the edited file in this chat."),
    ),
  ).toEqual([trackCard]);

  // R3 S2: every status command sends a new message and retires the old one.
  const beforeRoundStatus = (await dms(bridge, "mira")).length;
  await command(bridge, "mira", "status");
  const status = await waitFor("the status DM", async () => {
    const all = await dms(bridge, "mira");
    const last = all[all.length - 1];
    return all.length > beforeRoundStatus && last.content.includes("You have edited")
      ? last
      : undefined;
  });
  record("status", status.content);
  // The signups are closed, so the claim cap is fixed. D-117 removed the
  // timezone picker, so the status offers no change.
  expect(status.buttons).toEqual([]);
  const beforeStatus = (await dms(bridge, "mira")).length;
  await command(bridge, "mira", "status");
  await waitFor("the new status DM", async () =>
    (await dms(bridge, "mira")).length === beforeStatus + 1 ? true : undefined,
  );
  const mira = await dms(bridge, "mira");
  expect(mira[mira.length - 1].content).toBe(status.content);
  const retired = mira.filter((dm) => dm.content.includes("See the newer status below."));
  // The two older status messages (signup and this round) are retired.
  expect(retired).toHaveLength(2);
  for (const old of retired) {
    expect(old.buttons).toEqual([]);
  }

  // Keep the captured copy for the design review.
  mkdirSync("../target/e2e", { recursive: true });
  writeFileSync("../target/e2e/participant-components-copy.txt", copy.join("\n"), "utf8");
  await test.info().attach("participant-components-copy", {
    body: copy.join("\n"),
    contentType: "text/plain",
  });
});
