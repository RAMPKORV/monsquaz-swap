// Wave 3 participant playtest, persona "Tomas" (19, on a phone, never used a
// tracker). The host is driven through the real React UI for a five-person
// classic event; Tomas is the simulator person "theo" and we read only his
// DMs. This file is test evidence, not product code.
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  expect,
  test,
  bridgeValue,
  control,
  waitAssignment,
  type Bridge,
  runNextStep,
} from "../support";
import {
  act,
  advance,
  dms,
  shot,
  shotsDir,
  transcript,
  repoRoot,
  openHost,
  createClassicEvent,
  openSeedRound,
  openFirstExchange,
  state,
  PEOPLE,
} from "../playtest";

const THEO = "theo";
const OTHERS = ["mira", "jonas", "selma", "ines"] as const;

type Button = { customId: string; label: string };
type Select = { customId: string; options: Array<{ label: string; value: string }> };
type Dm = { content: string; buttons: Button[]; selects: Select[] };

test.setTimeout(900_000);

test("Tomas joins a five-person classic swap from his phone", async ({ page, bridge }) => {
  const dir = shotsDir("wave3", "participant-tomas");
  const notes = join(dir, "notes.txt");
  const log: Array<{
    step: string;
    messages: string[];
    rich: Dm[];
  }> = [];
  let step = 0;

  const note = async (name: string): Promise<void> => {
    step += 1;
    await page
      .waitForFunction(() => document.querySelectorAll(".skeleton").length === 0, null, {
        timeout: 15_000,
      })
      .catch(() => undefined);
    await page.waitForTimeout(150);
    await shot(page, dir, step, name);
    const text = await page.evaluate(() => {
      const main = document.querySelector("main") ?? document.body;
      return (main as HTMLElement).innerText.trim();
    });
    appendFileSync(notes, `\n## ${step}. ${name}\n\n${text}\n`, "utf8");
    console.log(`STEP ${step} ${name}`);
  };

  async function richDms(): Promise<Dm[]> {
    return (await bridgeValue(bridge, `/api/control/dm?user=${encodeURIComponent(THEO)}`)) as Dm[];
  }

  async function waitFor<T>(
    label: string,
    read: () => Promise<T | undefined>,
    timeoutMs = 25_000,
  ): Promise<T> {
    const deadline = Date.now() + timeoutMs;
    let last: T | undefined;
    while (Date.now() < deadline) {
      last = await read();
      if (last !== undefined) return last;
      await new Promise((done) => setTimeout(done, 50));
    }
    throw new Error(`timed out waiting for ${label}; last ${JSON.stringify(last)}`);
  }

  /** Freeze Tomas's inbox at this moment: plain copy plus the components. */
  async function read(label: string): Promise<void> {
    log.push({
      step: label,
      messages: await dms(bridge, THEO),
      rich: await richDms(),
    });
    appendFileSync(
      notes,
      `\n### Tomas DMs after ${label}\n\n${(await dms(bridge, THEO)).join("\n\n---\n\n")}\n`,
      "utf8",
    );
  }

  async function press(label: string, match: (dm: Dm) => boolean): Promise<Dm> {
    const message = await waitFor(`${THEO}'s ${label} button`, async () =>
      [...(await richDms())]
        .reverse()
        .find((dm) => match(dm) && dm.buttons.some((candidate) => candidate.label === label)),
    );
    const target = message.buttons.find((candidate) => candidate.label === label)!;
    await bridgeValue(bridge, "/api/control/interaction", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        kind: "button",
        user: THEO,
        custom_id: target.customId,
      }),
    });
    return message;
  }

  const has = (dm: Dm, label: string): boolean =>
    dm.buttons.some((candidate) => candidate.label === label);
  // MSW-251: every participant DM names the event first.
  const isOffer = (dm: Dm): boolean => dm.content.includes("A track for you.");
  const isJoin = (dm: Dm): boolean => dm.content.includes("You're in.");

  // ---------------------------------------------------------------- host ---
  await page.goto(bridge.url);
  await expect(page.getByRole("heading", { name: "Set up Monsquaz Swap" })).toBeVisible();
  await note("first-launch");

  await openHost(page, bridge);
  await note("bot-connected");

  await createClassicEvent(page, "Tomas Test Swap");
  await note("event-created");

  await openSeedRound(page);
  await note("seed-round-open");

  // -------------------------------------------------------------- Tomas ----
  await act(bridge, THEO, "join");
  const joinDm = await waitFor("Tomas's join DM", async () => (await richDms()).find(isJoin));
  const packDm = await waitFor("Tomas's starter pack", async () =>
    (await richDms()).find((dm) => !isJoin(dm) && dm.content.length > 0 && !isOffer(dm)),
  );
  await read("join and pack");
  console.log(`JOIN BUTTONS ${JSON.stringify(joinDm.buttons.map((b) => b.label))}`);
  console.log(`PACK ${packDm.content}`);

  // The cap picker: the join asks for no number. One control opens it, and
  // Tomas picks 4 and reads the answer.
  await press("Change limit", isJoin);
  const picker = await waitFor("the claim cap picker", async () =>
    (await richDms()).find((dm) => dm.content.includes("How many tracks")),
  );
  console.log(`PICKER ${picker.content} ${JSON.stringify(picker.buttons.map((b) => b.label))}`);
  await read("claim cap picker");
  const select = picker.selects.find((menu) => menu.options.length > 0);
  const offered = picker.buttons.find((b) => /^\d+$/.test(b.label));
  if (select) {
    const four = select.options.find((option) => option.label === "4");
    console.log(
      `PICKER SELECT ${select.customId} options ${JSON.stringify(select.options.map((o) => o.label))}`,
    );
    await bridgeValue(bridge, "/api/control/interaction", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        kind: "select",
        user: THEO,
        custom_id: select.customId,
        values: [four?.value ?? "4"],
      }),
    });
  } else if (offered) {
    await bridgeValue(bridge, "/api/control/interaction", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        kind: "button",
        user: THEO,
        custom_id: offered.customId,
      }),
    });
  }
  await waitFor("the claim cap confirmation", async () =>
    (await richDms()).find((dm) => dm.content.includes("You will edit at most")),
  );
  await read("claim cap confirmed");

  await act(bridge, THEO, "seed");
  await waitFor("Tomas's seed receipt", async () =>
    (await richDms()).find((dm) => dm.content.includes("Your seed is in")),
  );
  await read("seed receipt");

  for (const person of OTHERS) {
    await act(bridge, person, "join");
    await act(bridge, person, "seed");
  }
  await waitFor("five participants", async () => {
    const counts = await state(bridge);
    return counts.participants === 5 && counts.tracks === 5 ? counts : undefined;
  });
  await page.reload();
  await note("five-joined-five-seeded");

  await page.reload();
  await page
    .getByRole("button", { name: /^(Lock the participants|Close Round 1|Close joining)$/ })
    .first()
    .click({ timeout: 20_000 });
  await note("roster-lock-dialog");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: /^Close (Round 1|joining)$/ })
    .click();
  // The toast is brief; the state it names is the assertion.
  await expect(page.getByText(/Round 1 complete/)).toBeVisible();
  await note("roster-locked");

  await runNextStep(page, "Open schedule planner");
  await expect(page.getByRole("heading", { name: "Schedule planner" })).toBeVisible();
  await note("planner");
  await page.getByRole("button", { name: "Generate plan" }).click();
  await expect(page.getByRole("heading", { name: "Assignment matrix" })).toBeVisible();
  await note("plan-generated");
  await page.getByRole("button", { name: "Lock schedule", exact: true }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Lock schedule" }).click();
  await page.getByRole("button", { name: "Mission control", exact: true }).click();
  await note("schedule-locked");

  await openFirstExchange(page);
  await note("round-2-opened");

  // Offer, the private explanation, then Claim.
  const offer = await waitFor("Tomas's offer", async () =>
    [...(await richDms())].reverse().find(isOffer),
  );
  console.log(`OFFER ${offer.content} ${JSON.stringify(offer.buttons.map((b) => b.label))}`);
  await read("offer");

  await press("What happens?", isOffer);
  await page.waitForTimeout(1_500);
  const explanation = (await dms(bridge, THEO)).find((message) =>
    message.includes("Claim it and the file arrives"),
  );
  appendFileSync(
    notes,
    `\n### What happens? answer in the inbox: ${explanation ?? "NOT IN THE INBOX (ephemeral only)"}\n`,
    "utf8",
  );
  await read("what happens");
  await note("host-offer-sent");

  await press("Claim", isOffer);
  const file = await waitFor("Tomas's track file", async () =>
    (await richDms()).find((dm) => dm.content.includes("Your Round 2 track. Edit")),
  );
  const card = await waitFor("Tomas's track card", async () =>
    (await richDms()).find((dm) => dm.content.includes("Your Round 2 track is due")),
  );
  await read("claimed: track card and file");
  console.log(`FILE ${file.content}`);
  console.log(`CARD ${card.content}`);
  await page.reload();
  await note("round-2-claimed");

  // The other four file on time so the round can close; only Tomas holds his
  // edit until after the deadline.
  for (const person of OTHERS) {
    await control(bridge, "claim", person);
    await waitAssignment(bridge, person, "Claimed");
    await control(bridge, "submit", person);
    await waitAssignment(bridge, person, "Submitted");
  }

  // The progress reminder. The fixed test clock starts at 08:53 UTC and the
  // host timezone is Europe/Stockholm, so the 50% step lands at 22:53 local,
  // inside the quiet hours. Step an hour at a time until the bot speaks.
  await advance(bridge, 12 * 60);
  let reminder: Dm | undefined;
  for (let extra = 0; extra <= 10; extra += 1) {
    reminder = (await richDms()).find(
      (dm) => dm.content.includes("Send your edited file here.") && has(dm, "Extend"),
    );
    if (reminder) break;
    await advance(bridge, 60);
    await new Promise((done) => setTimeout(done, 700));
  }
  if (!reminder) {
    throw new Error(
      `no progress reminder in the inbox; got ${JSON.stringify(await dms(bridge, THEO))}`,
    );
  }
  await read("reminder");
  console.log(
    `REMINDER ${reminder.content} ${JSON.stringify(reminder.buttons.map((b) => b.label))}`,
  );
  await page.reload();
  await note("reminder-due");

  // Extend: the reminder button asks first, in a transient private message.
  // The simulator keeps that answer out of the DM history, so continue with
  // the documented command to reach a durable extension.
  await press("Extend", (dm) => dm.content.includes("Send your edited file here."));
  await page.waitForTimeout(1_500);
  appendFileSync(
    notes,
    `\n### after pressing Extend on the reminder (new inbox messages): ${JSON.stringify((await dms(bridge, THEO)).slice(-2))}\n`,
    "utf8",
  );
  await read("after pressing Extend");

  await bridgeValue(bridge, "/api/control/interaction", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ kind: "command", user: THEO, name: "extend" }),
  });
  const hours = await waitFor("the extension hour buttons", async () =>
    [...(await richDms())].reverse().find((dm) => dm.content.includes("Pick how much more time")),
  );
  await read("extend command");
  console.log(`HOURS ${hours.content} ${JSON.stringify(hours.buttons.map((b) => b.label))}`);
  await press("6 more hours", (dm) => dm.content === hours.content);
  const outcome = await waitFor("the extension outcome", async () =>
    // D-118: "Always ask the host" is the default, so the request waits.
    (await richDms()).find((dm) =>
      dm.content.includes("Your request for 6 more hours went to the host."),
    ),
  );
  await read("extension outcome");
  console.log(`EXTENDED ${outcome.content}`);
  await page.reload();
  await note("extension-taken");

  // The deadline passes with the extension request open: the turn waits for
  // the host. The host refuses, and the overdue turn becomes the decision.
  await advance(bridge, 20 * 60);
  await page.reload();
  await page.getByRole("button", { name: "Refuse", exact: true }).click();
  await page.reload();
  await page
    .getByRole("button", { name: "Mark missed" })
    .first()
    .waitFor({ state: "visible", timeout: 20_000 });
  await note("overdue-queue");

  await act(bridge, THEO, "submit");
  const late = await waitFor("the late receipt", async () =>
    (await richDms()).find((dm) => dm.content.includes("It arrived late")),
  );
  await read("late file accepted");
  console.log(`LATE ${late.content}`);
  await page.reload();
  await note("late-file-received");

  // Finish rounds 3 to 5 so the album can be revealed.
  for (const round of [3, 4, 5]) {
    await page.reload();
    const open = page.getByRole("button", { name: `Open Round ${round}` });
    await open.first().waitFor({ state: "visible", timeout: 20_000 });
    await open.click();
    await page.waitForTimeout(400);
    for (const person of [THEO, ...OTHERS]) {
      await control(bridge, "claim", person);
      await waitAssignment(bridge, person, "Claimed");
      await control(bridge, "submit", person);
      await waitAssignment(bridge, person, "Submitted");
    }
    await page.reload();
    await note(`round-${round}-done`);
  }
  await read("after round 5");

  // Reveal and publish; Tomas reads the reveal DM.
  await page.getByRole("button", { name: "Reveal", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  await note("reveal-preview");
  await page.getByRole("button", { name: "Publish reveal" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Publish reveal" }).click();
  await page.waitForTimeout(800);
  await note("reveal-published");

  const reveal = await waitFor("Tomas's reveal DM", async () =>
    (await richDms()).find((dm) => dm.content.includes("Tomas Test Swap is live")),
  );
  await read("reveal");
  console.log(`REVEAL ${reveal.content}`);

  // The full feed, as delivered.
  await transcript(bridge, PEOPLE, join(dir, "participant-feed.txt"));
  writeFileSync(join(dir, "tomas-dms.json"), JSON.stringify(log, null, 2), "utf8");
  appendFileSync(notes, `\nScreenshots and the DM log are in ${dir}\n`, "utf8");
  console.log(`ARTIFACTS ${dir}`);
});
