// MSW-141 (D-079): an enabled action must do what the registry promises.
//
// The test drives every registered action through its command in the demo and
// checks the visible result that the action's consequence key names. A command
// that stops applying its change fails here, not in a review.
//
// The demo does not persist every host action. `offer-fill-in`, and
// `pass-fill-in` (the two fill-in commands the preview leaves alone) are driven
// too: the test checks the precondition the registry names ("track stranded",
// an eligible person) and that the command accepts it. The visible result of
// those two is covered by the Playwright census, not here. See
// docs/UX_CONTRACT.md.
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { nowSecs } from "../format";
import type { EventDraft } from "../types";
import {
  assignFillIn,
  createEvent,
  decideDeadline,
  extendSeedDeadline,
  loadFillInReview,
  loadMissionControl,
  loadRevealPackage,
  loadSetup,
  lockRoster,
  moveRoundDeadline,
  openRound,
  openSeedRound,
  passFillIn,
  redactTrackComment,
  revealEvent,
  resetDemoReveal,
  saveEventSettings,
  startEvent,
  startFillInList,
  addTrackComment,
  blockPerson,
  listBlocks,
  loadPeople,
  unblockPerson,
} from "../data/client";
import { resetDemoBlocks } from "../data/demo";
import { resolveAction } from "./actions";

let draft: EventDraft;

beforeAll(async () => {
  window.history.replaceState({}, "", "/?demo=1");
  draft = (await loadSetup("default")).draft;
});

afterEach(() => {
  resetDemoReveal();
});

describe("action agreement (MSW-141)", () => {
  it("lock-roster locks the roster and reports the people in it", async () => {
    const spec = resolveAction("lock-roster");
    expect(spec.consequenceKey).toBe("copy.lock.change");
    const lock = await lockRoster();
    expect(lock.active).toBeGreaterThan(0);
  });

  it("start-event opens the first round with a plan", async () => {
    const spec = resolveAction("start-event");
    expect(spec.consequenceKey).toBe("copy.start.change");
    const plan = await startEvent();
    expect(plan.matrix.length).toBeGreaterThan(0);
  });

  it("open-round opens the round it names for the roster", async () => {
    const spec = resolveAction("open-round");
    expect(spec.consequenceKey).toBe("copy.openRound.change");
    const opened = await openRound(1);
    expect(opened.round).toBe(1);
    expect(opened.offers).toBeGreaterThan(0);
  });

  it("reveal publishes the titles and the album", async () => {
    const spec = resolveAction("reveal");
    expect(spec.irreversible).toBe(true);
    const result = await revealEvent();
    expect(result.published).toBe(true);
  });

  it("create-event creates the event that the draft names", async () => {
    const spec = resolveAction("create-event");
    expect(spec.consequenceKey).toBe("actions.createEvent");
    const created = await createEvent(draft);
    expect(created.name).toBe(draft.name);
  });

  it("save-event-settings saves the current event", async () => {
    const spec = resolveAction("save-event-settings");
    expect(spec.consequenceKey).toBe("actions.saveEventSettings");
    const saved = await saveEventSettings(draft);
    expect(saved.draft.name).toBe(draft.name);
  });

  it("start-another-event creates a second event from these values", async () => {
    const spec = resolveAction("start-another-event");
    expect(spec.command).toBe("createEvent");
    const created = await createEvent(draft);
    expect(created.name).toBe(draft.name);
  });

  it("open-seed-round opens the seed round", async () => {
    const spec = resolveAction("open-seed-round");
    expect(spec.consequenceKey).toBe("actions.openSeedRound");
    const summary = await openSeedRound(nowSecs() + 86_400, null);
    expect(summary.seedRoundOpen).toBe(true);
  });

  it("extend-seed-deadline moves the seed deadline", async () => {
    const spec = resolveAction("extend-seed-deadline");
    expect(spec.consequenceKey).toBe("actions.extendSeedDeadline");
    const at = Math.floor(nowSecs()) + 3 * 86_400;
    const summary = await extendSeedDeadline(at);
    expect(summary.seedDeadlineAt).toBe(at);
  });

  it("move-round-deadline moves the deadline that the mission screen shows", async () => {
    const spec = resolveAction("move-round-deadline");
    expect(spec.consequenceKey).toBe("actions.moveRoundDeadline");
    const at = Math.floor(nowSecs()) + 2 * 86_400;
    await moveRoundDeadline(1, at, "host moved the round deadline");
    const mission = await loadMissionControl("default");
    expect(mission.event?.roundDeadlineAt).toBe(at);
  });

  it("mark-turn-missed ends the turn on the mission screen", async () => {
    const spec = resolveAction("mark-turn-missed");
    expect(spec.irreversible).toBe(true);
    const mission = await loadMissionControl("default");
    const assignmentId = mission.decisions.find((decision) => decision.assignmentId)?.assignmentId;
    expect(assignmentId, "the default fixture has a blocked turn").toBeTruthy();
    await decideDeadline(assignmentId!, "missed", 0, "the holder did not submit");
    const after = await loadMissionControl("default");
    expect(after.decisions.some((decision) => decision.assignmentId === assignmentId)).toBe(false);
  });

  it("offer-fill-in offers a stranded track to an eligible person", async () => {
    const spec = resolveAction("offer-fill-in");
    expect(spec.offeredIn).toContain("no one can take the track");
    const review = await loadFillInReview("SUENNZ", 1);
    expect(review.candidates.length, "the demo lists an eligible person").toBeGreaterThan(0);
    await expect(
      assignFillIn("SUENNZ", 1, review.candidates[0]!.participantId),
    ).resolves.toBeUndefined();
  });

  it("start-fill-in-list offers the track down the ordered list", async () => {
    const spec = resolveAction("start-fill-in-list");
    expect(spec.consequenceKey).toBe("actions.startFillInList");
    const review = await loadFillInReview("SUENNZ", 1);
    const ids = review.candidates.map((candidate) => candidate.participantId);
    expect(ids.length).toBeGreaterThan(1);
    const result = await startFillInList("SUENNZ", 1, ids);
    expect(result.offeredTo).toBe(ids[0]);
  });

  it("pass-fill-in keeps the track unchanged when the review passes it", async () => {
    const spec = resolveAction("pass-fill-in");
    expect(spec.irreversible).toBe(true);
    const review = await loadFillInReview("SUENNZ", 1);
    expect(review.passable, "the demo review is passable").toBe(true);
    await expect(passFillIn("SUENNZ", 1)).resolves.toBeUndefined();
  });

  it("publish-reveal publishes what the reveal screen shows", async () => {
    const spec = resolveAction("publish-reveal");
    expect(spec.irreversible).toBe(true);
    const result = await revealEvent();
    expect(result.published).toBe(true);
  });

  it("ban-participant removes the person and blocks them in this event", async () => {
    resetDemoBlocks();
    const spec = resolveAction("ban-participant");
    expect(spec.consequenceKey).toBe("actions.banParticipant");
    const before = await loadPeople("default");
    const row = before.rows.find((entry) => entry.status !== "Left" && entry.status !== "Removed");
    expect(row, "the default fixture has a person in the event").toBeTruthy();
    const list = await blockPerson({
      account: row!.id,
      displayName: row!.displayName,
      everyEvent: false,
      hideCredit: false,
      note: "",
    });
    expect(list.entries.some((entry) => entry.userId === row!.id && entry.eventId !== null)).toBe(
      true,
    );
    const after = (await loadPeople("default")).rows.find((entry) => entry.id === row!.id);
    expect(after?.status).toBe("Removed");
    expect(after?.blocked).toBe(true);
    resetDemoBlocks();
  });

  it("block-person blocks a pasted account for every event", async () => {
    resetDemoBlocks();
    const spec = resolveAction("block-person");
    expect(spec.consequenceKey).toBe("actions.blockPerson");
    const list = await blockPerson({
      account: "https://discord.com/users/391204857720193024",
      displayName: "",
      everyEvent: true,
      hideCredit: false,
      note: "",
    });
    expect(list.entries).toEqual([
      expect.objectContaining({ userId: "391204857720193024", eventId: null }),
    ]);
    resetDemoBlocks();
  });

  it("unblock-person lifts the block in its own scope", async () => {
    resetDemoBlocks();
    const spec = resolveAction("unblock-person");
    expect(spec.consequenceKey).toBe("actions.unblockPerson");
    await blockPerson({
      account: "391204857720193024",
      displayName: "nightjar",
      everyEvent: true,
      hideCredit: false,
      note: "",
    });
    const list = await unblockPerson("391204857720193024", null);
    expect(list.entries).toEqual([]);
    expect((await listBlocks()).entries).toEqual([]);
  });

  it("redact-comment removes the comment from the album", async () => {
    const spec = resolveAction("redact-comment");
    expect(spec.irreversible).toBe(true);
    const before = await loadRevealPackage("default");
    const trackCode = before.album[0]!.trackCode;
    const withComment = await addTrackComment(trackCode, "host", "comment", "Remove me");
    const commentId = withComment.album
      .flatMap((track) => track.comments)
      .find((comment) => comment.body === "Remove me")?.id;
    expect(commentId, "the demo saved the comment").toBeTruthy();
    const after = await redactTrackComment(commentId!);
    expect(
      after.album.flatMap((track) => track.comments).some((comment) => comment.id === commentId),
    ).toBe(false);
  });
});
