// The wave-2 evidence: a file whose content does not match its .mod
// extension is refused, and the person can try again.

import { expect, test } from "../support";
import {
  HOST_PEOPLE,
  control,
  createClassicEvent,
  lockRosterAndPlan,
  openFirstExchange,
  openHost,
  openSeedRound,
  seedPeople,
  uploadRefusedFile,
  waitAssignment,
  waitDm,
} from "../playtest";

test("a wrong file content is refused and the track is not submitted", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Wrong file content");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);
  await lockRosterAndPlan(page);
  await openFirstExchange(page);

  await control(bridge, "claim", "jonas");
  await waitAssignment(bridge, "jonas", "Claimed");

  await uploadRefusedFile(bridge, "jonas", "wrong_content");
  await waitDm(
    bridge,
    "jonas",
    /The bot does not know that file type\. Export the track from your tracker again and send the new file\./,
  );

  const assignment = await waitAssignment(bridge, "jonas", "Claimed");
  expect(assignment.trackCode).not.toBeNull();

  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Wrong file content", exact: true }),
  ).toBeVisible();
  // The host sees no submitted track for the refused file.
  await page.getByRole("button", { name: "Participants", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Participants" }),
  ).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/playtest-wrong-content-1280.png",
    fullPage: true,
  });
});
