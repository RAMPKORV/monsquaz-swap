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
  /** The pause length the engine moves open deadlines by on resume. */
  shiftSecs: number;
  /** The late seeds the host accepted or declined. */
  decidedLateSeeds: string[];
  /** The assignments whose decision the host resolved in the preview. */
  resolvedAssignments: string[];
  /** D-125: the preview stopped the queue. */
  queueStopped: boolean;
  /** D-126: when the preview stop opened the title round. */
  queueStoppedAt: number | null;
  /** R14: the preview published the reveal in this session. */
  revealed: boolean;
};

function blank(): DemoEventState {
  return {
    paused: null,
    pausedAt: null,
    roundDeadlineAt: null,
    seedDeadlineAt: null,
    shiftSecs: 0,
    decidedLateSeeds: [],
    resolvedAssignments: [],
    queueStopped: false,
    queueStoppedAt: null,
    revealed: false,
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
  // The engine moves every open deadline by the pause length on resume. An
  // explicit preview move already names its absolute instant, so only the
  // fixture deadlines need the shift later.
  state.shiftSecs += shiftSecs;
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

/** D-125: the preview stops the queue, so the stop control goes away. */
export function demoStopQueue(): void {
  state.queueStopped = true;
  state.queueStoppedAt = Math.floor(Date.now() / 1000);
}

/** R14: the preview published the reveal. */
export function demoRevealPublished(): void {
  state.revealed = true;
}

export function demoIsRevealed(): boolean {
  return state.revealed;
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
  if (state.shiftSecs !== 0) {
    // MSW-113: the same rule as the engine. A deadline the host set after the
    // resume is absolute, so only the fixture deadlines take the shift.
    if (state.seedDeadlineAt === null && event.seedDeadlineAt != null) {
      event.seedDeadlineAt += state.shiftSecs;
    }
    if (state.roundDeadlineAt === null && event.roundDeadlineAt != null) {
      event.roundDeadlineAt += state.shiftSecs;
    }
    for (const decision of mission.decisions) {
      if (decision.dueAt != null) {
        decision.dueAt += state.shiftSecs;
      }
    }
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
  if (state.queueStopped && mission.queueOverview) {
    mission.queueOverview.stopped = true;
    mission.queueOverview.done = true;
    mission.queueOverview.openTurns = 0;
    mission.queueOverview.tracksOut = 0;
    mission.queueOverview.nextReleaseAt = 0;
    // D-126: the title deadline stays on Mission control after the stop.
    mission.queueOverview.titlesDueAt = state.queueStoppedAt
      ? state.queueStoppedAt + 24 * 3600
      : null;
    event.stage = event.stage === "Paused" ? "Paused" : "Active";
    event.phase = event.stage === "Paused" ? "paused" : "rounds-complete";
  }
  return mission;
}
