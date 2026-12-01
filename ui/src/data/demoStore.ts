// MSW-277: a preview build must not claim a change that did not happen.
//
// The demo applies the host actions that are cheap to apply here: pause,
// resume, a moved seed or round deadline, an extended deadline, a decided
// late seed, and a resolved decision. The mission snapshot reads this store,
// so the screen matches the toast. Every other host action says one truth
// line in the app and changes nothing.
import type { MissionControl } from "../types";

type DemoEventState = {
  /** null: as the fixture says. */
  paused: boolean | null;
  pausedAt: number | null;
  roundDeadlineAt: number | null;
  seedDeadlineAt: number | null;
  /** The late seeds the host accepted or declined. */
  decidedLateSeeds: string[];
  /** The assignments whose decision the host resolved in the preview. */
  resolvedAssignments: string[];
};

function blank(): DemoEventState {
  return {
    paused: null,
    pausedAt: null,
    roundDeadlineAt: null,
    seedDeadlineAt: null,
    decidedLateSeeds: [],
    resolvedAssignments: [],
  };
}

let state = blank();

export function resetDemoEvent(): void {
  state = blank();
}

export function demoEventState(): DemoEventState {
  return state;
}

export function demoPause(pausedAt: number): void {
  state.paused = true;
  state.pausedAt = pausedAt;
}

export function demoResume(shiftSecs: number): void {
  state.paused = false;
  state.pausedAt = null;
  if (state.roundDeadlineAt !== null) {
    state.roundDeadlineAt += shiftSecs;
  }
  if (state.seedDeadlineAt !== null) {
    state.seedDeadlineAt += shiftSecs;
  }
}

export function demoSetSeedDeadline(deadlineAt: number): void {
  state.seedDeadlineAt = deadlineAt;
}

export function demoSetRoundDeadline(deadlineAt: number): void {
  state.roundDeadlineAt = deadlineAt;
}

export function demoShiftRoundDeadline(base: number | null, secs: number): void {
  state.roundDeadlineAt = (state.roundDeadlineAt ?? base ?? 0) + secs;
}

export function demoDecideLateSeed(id: string): void {
  state.decidedLateSeeds.push(id);
}

export function demoResolveAssignment(assignmentId: string): void {
  state.resolvedAssignments.push(assignmentId);
}

/** Apply the store to the fixture snapshot. The preview never edits the file. */
export function applyDemoEventState(mission: MissionControl): MissionControl {
  const event = mission.event;
  if (!event) {
    return mission;
  }
  if (state.paused === true) {
    event.stage = "Paused";
    event.phase = "paused";
    event.pausedAt = state.pausedAt;
  } else if (state.paused === false && event.stage === "Paused") {
    // shortcut: the preview resumes into the open exchange round, upgrade when
    // a paused preview must return to a seed round or a schedule review.
    event.stage = "Active";
    event.phase = "exchange-round";
    event.pausedAt = null;
  }
  if (state.seedDeadlineAt !== null) {
    event.seedDeadlineAt = state.seedDeadlineAt;
    event.seedRoundOpen = true;
  }
  if (state.roundDeadlineAt !== null) {
    event.roundDeadlineAt = state.roundDeadlineAt;
  }
  if (state.decidedLateSeeds.length > 0) {
    mission.lateSeeds = mission.lateSeeds.filter(
      (seed) => !state.decidedLateSeeds.includes(seed.id),
    );
    event.lateSeedCount = mission.lateSeeds.length;
  }
  if (state.resolvedAssignments.length > 0) {
    mission.decisions = mission.decisions.filter(
      (decision) =>
        !decision.assignmentId || !state.resolvedAssignments.includes(decision.assignmentId),
    );
  }
  return mission;
}
