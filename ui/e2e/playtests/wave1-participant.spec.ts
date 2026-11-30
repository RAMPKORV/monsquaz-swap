// Wave 1, persona "participant": run the whole classic event from the host's
// side, but judge only what the bot sends a participant.
//
// The feed is captured after every host action. The two failure paths are
// tried where the rig allows: a file the app refuses (wrong format and a late
// file). A closed DM is not in the simulator, so the private-thread fallback
// cannot be driven here; that gap is reported.
import { expect, test, bridgeToken, waitAssignment } from "../support";
import {
  act,
  advance,
  dms,
  shot,
  shotsDir,
  state,
  transcript,
} from "../playtest";

const ACTIVE = ["mira", "jonas", "selma", "theo", "ines"];
const dir = shotsDir("wave1", "participant");

function stamps(text: string): number[] {
  return [...text.matchAll(/<t:(\d+):[a-zA-Z]>/g)].map((match) =>
    Number(match[1]),
  );
}

function lastStamp(text: string): number {
  const all = stamps(text);
  return all.length === 0 ? 0 : all[all.length - 1];
}

async function now(bridge: { url: string }): Promise<number> {
  const response = await fetch(`${bridge.url}/api/control/state`);
  const body = (await response.json()) as { value: { clock: number } };
  return body.value.clock;
}

/** Wait until a participant has at least `count` messages. */
async function settle(
  bridge: Parameters<typeof dms>[0],
  user: string,
  count: number,
): Promise<string[]> {
  const deadline = Date.now() + 15_000;
  let feed: string[] = [];
  while (Date.now() < deadline) {
    feed = await dms(bridge, user);
    if (feed.length >= count) {
      return feed;
    }
    await new Promise((done) => setTimeout(done, 50));
  }
  return feed;
}

async function feedLength(bridge: Parameters<typeof dms>[0], user: string) {
  return (await dms(bridge, user)).length;
}

/** Send a file as a participant with a chosen name (used for refusals). */
async function sendNamed(
  bridge: { url: string },
  user: string,
  file_name: string,
): Promise<void> {
  const response = await fetch(`${bridge.url}/api/control/participant`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, action: "submit", file_name }),
  });
  const body = (await response.json()) as { error?: string };
  if (!response.ok) {
    throw new Error(body.error ?? "the file was not injected");
  }
}

test("a participant reads the whole classic event from the DMs", async ({
  page,
  bridge,
}) => {
  test.setTimeout(900_000);
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await shot(page, dir, 1, "first-run");

  // Host connects the bot.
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
  await page.locator("#bot-test-user").selectOption("910000000000000001");
  await page.getByRole("button", { name: "Send test", exact: true }).click();
  await expect(page.getByText(/^Test message sent\./)).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();

  // Host creates the event with the defaults.
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await page.locator("#event-name").fill("Sunday Swap");
  await shot(page, dir, 2, "wizard-basics");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await shot(page, dir, 3, "wizard-review");
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(
    page.getByRole("heading", { name: "Sunday Swap", exact: true }),
  ).toBeVisible();
  await shot(page, dir, 4, "mission-control-join-card");

  // Host uploads the pack and opens the seed round.
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open Round 1" }).click();
  await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();
  await shot(page, dir, 5, "seed-round-open");

  // The join card text, as the host copies it to the server.
  const joinCard = await page.locator(".join-card").innerText();
  console.log("JOIN CARD >>>\n" + joinCard + "\n<<< JOIN CARD");

  // mira joins: the first DM a participant ever sees.
  await act(bridge, "mira", "join");
  await settle(bridge, "mira", 1);
  await shot(page, dir, 6, "mira-joined");
  console.log("MIRA AFTER JOIN", JSON.stringify(await dms(bridge, "mira")));

  // mira sends a seed.
  const beforeSeed = await feedLength(bridge, "mira");
  await act(bridge, "mira", "seed");
  await settle(bridge, "mira", beforeSeed + 1);
  console.log("MIRA AFTER SEED", JSON.stringify(await dms(bridge, "mira")));

  // The other four join and seed.
  for (const user of ACTIVE.slice(1)) {
    await act(bridge, user, "join");
    await act(bridge, user, "seed");
  }
  const counts = await state(bridge);
  expect(counts.participants).toBe(5);
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Sunday Swap", exact: true }),
  ).toBeVisible();
  await shot(page, dir, 7, "all-seeded");

  // Host locks the roster and locks the schedule.
  await page
    .getByRole("button", { name: "Close seed round and lock roster", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Seed round closed");
  await shot(page, dir, 8, "roster-locked");
  await page.getByRole("button", { name: "Open schedule planner" }).click();
  await expect(
    page.getByRole("heading", { name: "Schedule planner" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Generate plan" }).click();
  await expect(
    page.getByRole("heading", { name: "Assignment matrix" }),
  ).toBeVisible();
  await shot(page, dir, 9, "plan-generated");
  await page
    .getByRole("button", { name: "Lock schedule", exact: true })
    .first()
    .click();
  await page.getByRole("dialog").getByRole("button", { name: "Lock schedule" }).click();
  await page.getByRole("button", { name: "Mission control" }).click();
  await expect(page.getByRole("button", { name: "Open Round 2" })).toBeVisible();

  // Round 2: the first offer.
  const beforeOffer = await feedLength(bridge, "mira");
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");
  const withOffer = await settle(bridge, "mira", beforeOffer + 1);
  const offer = withOffer[withOffer.length - 1];
  await shot(page, dir, 10, "round-2-offers");
  console.log("MIRA OFFER", JSON.stringify(offer));

  // mira claims. The claim answers with the track file.
  const beforeClaim = await feedLength(bridge, "mira");
  await act(bridge, "mira", "claim");
  await waitAssignment(bridge, "mira", "Claimed");
  const withClaim = await settle(bridge, "mira", beforeClaim + 1);
  console.log("MIRA CLAIM", JSON.stringify(withClaim.slice(beforeClaim)));
  await shot(page, dir, 11, "mira-claimed");

  // A file the app refuses: wrong format for the track.
  const beforeWrong = await feedLength(bridge, "mira");
  await sendNamed(bridge, "mira", "mira-notes.txt");
  const withWrong = await settle(bridge, "mira", beforeWrong + 1);
  console.log("MIRA WRONG FORMAT", JSON.stringify(withWrong.slice(beforeWrong)));
  await shot(page, dir, 12, "mira-file-refused");

  // Reminders: walk the clock to the progress reminder and then near the due.
  const due = lastStamp(withClaim[withClaim.length - 1]);
  expect(due).toBeGreaterThan(0);
  const start = await now(bridge);
  const window = due - start;
  const beforeReminder = await feedLength(bridge, "mira");
  await advance(bridge, Math.floor(window / 2 / 60));
  await settle(bridge, "mira", beforeReminder + 1);
  const atHalf = await dms(bridge, "mira");
  console.log("MIRA AT 50%", JSON.stringify(atHalf.slice(beforeReminder)));
  await shot(page, dir, 13, "mira-50-percent");

  const beforeEighty = await feedLength(bridge, "mira");
  await advance(bridge, Math.floor((window * 0.3) / 60));
  await settle(bridge, "mira", beforeEighty + 1);
  const atEighty = await dms(bridge, "mira");
  console.log("MIRA AT 80%", JSON.stringify(atEighty.slice(beforeEighty)));

  const beforeNinety = await feedLength(bridge, "mira");
  await advance(bridge, Math.floor((window * 0.15) / 60));
  await settle(bridge, "mira", beforeNinety + 1);
  const atNinety = await dms(bridge, "mira");
  console.log("MIRA AT 95%", JSON.stringify(atNinety.slice(beforeNinety)));
  await shot(page, dir, 14, "mira-95-percent");

  // mira submits before the deadline; the receipt is the answer.
  const beforeSubmit = await feedLength(bridge, "mira");
  await act(bridge, "mira", "submit");
  await waitAssignment(bridge, "mira", "Submitted");
  const withSubmit = await settle(bridge, "mira", beforeSubmit + 1);
  console.log("MIRA SUBMIT RECEIPT", JSON.stringify(withSubmit.slice(beforeSubmit)));
  await shot(page, dir, 15, "mira-submitted");

  // jonas claims and skips.
  const beforeSkipOffer = await feedLength(bridge, "jonas");
  await act(bridge, "jonas", "claim");
  await waitAssignment(bridge, "jonas", "Claimed");
  await settle(bridge, "jonas", beforeSkipOffer + 1);
  const beforeSkip = await feedLength(bridge, "jonas");
  await act(bridge, "jonas", "skip");
  await waitAssignment(bridge, "jonas", "SkippedAfterClaim");
  const withSkip = await settle(bridge, "jonas", beforeSkip + 1);
  console.log("JONAS SKIP RECEIPT", JSON.stringify(withSkip.slice(beforeSkip)));
  await shot(page, dir, 16, "jonas-skipped");

  // The rest of round 2 submit.
  for (const user of ACTIVE.filter((name) => name !== "mira" && name !== "jonas")) {
    await act(bridge, user, "claim");
    await waitAssignment(bridge, user, "Claimed");
    await act(bridge, user, "submit");
    await waitAssignment(bridge, user, "Submitted");
  }
  await page.reload();
  await shot(page, dir, 17, "round-2-progress");

  // Round 3: theo misses the deadline, sends a late file, then skips.
  await page.getByRole("button", { name: "Open Round 3" }).click();
  await expect(page.locator(".toast")).toContainText("Round 3 opened");
  await shot(page, dir, 18, "round-3-open");
  for (const user of ACTIVE) {
    const before = await feedLength(bridge, user);
    await act(bridge, user, "claim");
    await waitAssignment(bridge, user, "Claimed");
    await settle(bridge, user, before + 1);
  }
  for (const user of ACTIVE.filter((name) => name !== "theo")) {
    await act(bridge, user, "submit");
    await waitAssignment(bridge, user, "Submitted");
  }
  const theoBeforeOverdue = await feedLength(bridge, "theo");
  await advance(bridge, 25 * 60);
  const withOverdue = await settle(bridge, "theo", theoBeforeOverdue + 1);
  console.log("THEO OVERDUE", JSON.stringify(withOverdue.slice(theoBeforeOverdue)));
  await shot(page, dir, 19, "theo-past-deadline");

  const theoBeforeLate = await feedLength(bridge, "theo");
  await act(bridge, "theo", "submit");
  const withLate = await settle(bridge, "theo", theoBeforeLate + 1);
  console.log("THEO LATE FILE", JSON.stringify(withLate.slice(theoBeforeLate)));
  await shot(page, dir, 20, "theo-late-file-refused");

  const theoBeforeSkip = await feedLength(bridge, "theo");
  await act(bridge, "theo", "skip");
  const withTheoSkip = await settle(bridge, "theo", theoBeforeSkip + 1);
  console.log("THEO SKIP", JSON.stringify(withTheoSkip.slice(theoBeforeSkip)));

  // Rounds 4 and 5.
  for (const round of [4, 5]) {
    await page.reload();
    await page.getByRole("button", { name: `Open Round ${round}` }).click();
    await expect(page.locator(".toast")).toContainText(`Round ${round} opened`);
    await shot(page, dir, 21 + round, `round-${round}-open`);
    for (const user of ACTIVE) {
      await act(bridge, user, "claim");
      await waitAssignment(bridge, user, "Claimed");
      const before = await feedLength(bridge, user);
      await act(bridge, user, "submit");
      await waitAssignment(bridge, user, "Submitted");
      const after = await settle(bridge, user, before + 1);
      console.log(
        `${user.toUpperCase()} R${round} SUBMIT`,
        JSON.stringify(after.slice(before)),
      );
    }
  }

  // Reveal.
  await page.reload();
  await shot(page, dir, 27, "before-reveal");
  await page.getByRole("button", { name: "Reveal event" }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Reveal event" })
    .click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  await shot(page, dir, 28, "reveal");
  const revealText = await page.locator("main").innerText();
  console.log("REVEAL SHOW >>>\n" + revealText.slice(0, 4000) + "\n<<< REVEAL SHOW");

  // Does any participant get a reveal DM?
  console.log("MIRA AFTER REVEAL", JSON.stringify(await dms(bridge, "mira")));
  console.log("THEO ALL", JSON.stringify(await dms(bridge, "theo")));

  await transcript(bridge, ACTIVE, `${dir}/participant-feed.txt`);
  // The control endpoint also works for a person who never joined.
  console.log("RUNE", JSON.stringify(await controlOrEmpty(bridge)));
});

async function controlOrEmpty(bridge: { url: string }): Promise<string[]> {
  const response = await fetch(
    `${bridge.url}/api/control/messages?user=${encodeURIComponent("rune")}`,
  );
  const body = (await response.json()) as { value?: string[] };
  return body.value ?? [];
}
