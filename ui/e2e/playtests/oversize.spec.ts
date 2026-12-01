// The wave-2 evidence: a file above the 20 MiB cap is refused before the
// download, and the assignment stays open for a smaller file.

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

test("a file above the cap is refused and the track stays with the person", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Oversize upload");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);
  await lockRosterAndPlan(page);
  await openFirstExchange(page);

  await control(bridge, "claim", "mira");
  await waitAssignment(bridge, "mira", "Claimed");

  await uploadRefusedFile(bridge, "mira", "oversize");
  await waitDm(
    bridge,
    "mira",
    /That file is a little more than 20 MB\. This event takes up to 20 MB\. Send a smaller file, or ask the host to raise the limit\./,
  );

  // The refusal is not a submission: the next step is to send a smaller file.
  const assignment = await waitAssignment(bridge, "mira", "Claimed");
  expect(assignment.trackCode).not.toBeNull();

  // The host still sees the open round and no finished track.
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Oversize upload", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("listitem").filter({ hasText: "R02" }).first(),
  ).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/playtest-oversize-1280.png",
    fullPage: true,
  });
});
