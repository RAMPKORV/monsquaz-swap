// The typed action registry (MSW-141, D-079).
//
// Every primary action is one entry here. An entry names the client command it
// runs, the state it is offered in, and the catalog key that says what it
// changes. A view reads the entry, so a string dispatch has nowhere to live:
// `Button actionId="..."` resolves the id and fails on an unknown one.
//
// `actions.test.ts` checks that every primary `Button` in the pilot views names
// an entry, that every entry is rendered by its view, and that every entry
// names a command that `data/client.ts` exports. `agreement.test.ts` drives
// each entry in the demo and checks the result it promises.

import type { MessageKey } from "../i18n";

export type ActionSpec = {
  /** The stable id in the `actionId` attribute. */
  id: string;
  /** The exported function in data/client.ts that runs it. */
  command: string;
  /** The view that renders the primary. */
  view: "mission" | "setup" | "reveal" | "fill-in" | "people" | "settings";
  /** The state the action is offered in, as the host sees it. */
  offeredIn: string;
  /** The catalog key that says what the action changes. */
  consequenceKey: MessageKey;
  /** True when the action cannot be undone. It then asks once. */
  irreversible: boolean;
  /**
   * Set when the action moves a deadline by a length of time, in hours
   * (D-098). The split button starts on this length.
   */
  durationDefault?: number;
  /**
   * The lengths the split button offers, in hours. It always contains
   * `durationDefault`. An entry with a duration default and no alternatives
   * fails `actions.test.ts`.
   */
  alternatives?: readonly number[];
  /**
   * The shortest and the longest length that the command takes, in hours. The
   * free field of the split button uses it. `actions.test.ts` checks it against
   * the range in the engine.
   */
  durationRange?: readonly [min: number, max: number];
};

/** The lengths of a registered duration action (D-098). */
export type DurationSpec = {
  defaultHours: number;
  alternatives: readonly number[];
  range: readonly [min: number, max: number];
};

export const actions: readonly ActionSpec[] = [
  // Mission control: the guidance primaries. The consequence keys are the
  // copy catalog's, so the card and the registry say the same thing.
  {
    id: "lock-roster",
    command: "lockRoster",
    view: "mission",
    offeredIn: "lock",
    consequenceKey: "copy.lock.change",
    irreversible: false,
  },
  {
    id: "start-event",
    command: "startEvent",
    view: "mission",
    offeredIn: "start",
    consequenceKey: "copy.start.change",
    irreversible: false,
  },
  {
    id: "open-round",
    command: "openRound",
    view: "mission",
    offeredIn: "open_round",
    consequenceKey: "copy.openRound.change",
    irreversible: false,
  },
  {
    id: "reveal",
    command: "revealEvent",
    view: "mission",
    offeredIn: "reveal",
    consequenceKey: "copy.reveal.change",
    irreversible: true,
  },

  // Setup: the create path and the draft it saves.
  {
    id: "create-event",
    command: "createEvent",
    view: "setup",
    offeredIn: "draft named",
    consequenceKey: "actions.createEvent",
    irreversible: false,
  },
  {
    id: "save-event-settings",
    command: "saveEventSettings",
    view: "setup",
    offeredIn: "draft edited",
    consequenceKey: "actions.saveEventSettings",
    irreversible: false,
  },
  // Mission control: the seed round and the round deadline.
  {
    id: "open-seed-round",
    command: "openSeedRound",
    view: "mission",
    offeredIn: "draft created",
    consequenceKey: "actions.openSeedRound",
    irreversible: false,
  },
  {
    id: "pass-track",
    command: "passFillIn",
    view: "mission",
    offeredIn: "no fill-in can take the track",
    consequenceKey: "actions.passTrack",
    irreversible: true,
  },
  {
    id: "reopen-seed-round",
    command: "reopenSeedRound",
    view: "mission",
    offeredIn: "schedule review",
    consequenceKey: "actions.reopenSeedRound",
    irreversible: false,
  },
  {
    id: "extend-seed-deadline",
    command: "extendSeedDeadline",
    view: "mission",
    offeredIn: "joining open",
    consequenceKey: "actions.extendSeedDeadline",
    irreversible: false,
  },
  {
    id: "move-round-deadline",
    command: "moveRoundDeadline",
    view: "mission",
    offeredIn: "round open",
    consequenceKey: "actions.moveRoundDeadline",
    irreversible: false,
  },
  {
    id: "mark-turn-missed",
    command: "decideDeadline",
    view: "mission",
    offeredIn: "turn blocked",
    consequenceKey: "actions.markTurnMissed",
    irreversible: true,
  },
  {
    id: "restore-participant",
    command: "answerRestore",
    view: "mission",
    offeredIn: "a participant asked to come back",
    consequenceKey: "actions.restoreParticipant",
    irreversible: false,
  },
  {
    id: "resume-event",
    command: "resumeEvent",
    view: "mission",
    offeredIn: "paused",
    consequenceKey: "actions.resumeEvent",
    irreversible: false,
  },
  {
    id: "stop-queue",
    command: "stopQueueEvent",
    view: "mission",
    offeredIn: "queue running",
    consequenceKey: "actions.stopQueue",
    irreversible: true,
  },
  {
    id: "extend-turn-deadline",
    command: "decideDeadline",
    view: "mission",
    offeredIn: "turn blocked",
    consequenceKey: "actions.extendTurnDeadline",
    irreversible: false,
    durationDefault: 6,
    alternatives: [1, 3, 6, 12, 24],
    durationRange: [1, 168],
  },

  // The fill-in launcher.
  {
    id: "offer-fill-in",
    command: "assignFillIn",
    view: "fill-in",
    offeredIn: "no one can take the track",
    consequenceKey: "actions.offerFillIn",
    irreversible: false,
  },
  {
    id: "start-fill-in-list",
    command: "startFillInList",
    view: "fill-in",
    offeredIn: "no one can take the track, ordered list",
    consequenceKey: "actions.startFillInList",
    irreversible: false,
  },
  {
    id: "pass-fill-in",
    command: "passFillIn",
    view: "fill-in",
    offeredIn: "no one can take the track, nobody eligible",
    consequenceKey: "actions.passFillIn",
    irreversible: true,
  },

  // The reveal.
  {
    id: "publish-reveal",
    command: "revealEvent",
    view: "reveal",
    offeredIn: "album checked",
    consequenceKey: "copy.reveal.change",
    irreversible: true,
  },
  {
    id: "redact-comment",
    command: "redactTrackComment",
    view: "reveal",
    offeredIn: "comment must not appear",
    consequenceKey: "actions.redactComment",
    irreversible: true,
  },

  // D-110: ban from the Participants row, block in advance, and unblock.
  {
    id: "ban-participant",
    command: "blockPerson",
    view: "people",
    offeredIn: "person in the event",
    consequenceKey: "actions.banParticipant",
    irreversible: true,
  },
  {
    id: "block-person",
    command: "blockPerson",
    view: "settings",
    offeredIn: "any time",
    consequenceKey: "actions.blockPerson",
    irreversible: false,
  },
  {
    id: "unblock-person",
    command: "unblockPerson",
    view: "settings",
    offeredIn: "person blocked",
    consequenceKey: "actions.unblockPerson",
    irreversible: false,
  },
];

const byId = new Map(actions.map((action) => [action.id, action]));

/** The entry for an action id. An unknown id fails where the view renders. */
export function resolveAction(id: string): ActionSpec {
  const spec = byId.get(id);
  if (!spec) {
    throw new Error(`The action "${id}" is not registered (D-079).`);
  }
  return spec;
}

/** True when the id is registered. The scan uses it; the views use resolveAction. */
export function isRegistered(id: string): boolean {
  return byId.has(id);
}

/** True when the id names a primary that runs no host command. */
export function isPassive(id: string): boolean {
  return passivePrimaries.some((entry) => entry.action === id);
}

/** The action id that a primary declares, checked against both lists. */
export function assertAction(id: string): string {
  if (!isRegistered(id) && !isPassive(id)) {
    throw new Error(`The primary "${id}" is not registered (D-079).`);
  }
  return id;
}

/**
 * The guidance model action names in specs/tla/SwapGuidance.tla, mapped to the
 * registry. The first-run card dispatches the name the model gives it, and this
 * map is the only place where that name becomes a typed id.
 */
export const guidanceActions: Readonly<Record<string, string>> = {
  lock_roster: "lock-roster",
  start_event: "start-event",
  open_round: "open-round",
  reveal: "reveal",
};

/** The registry id for a guidance model action name. */
export function guidanceActionId(name: string): string {
  const id = guidanceActions[name];
  if (!id) {
    throw new Error(`The guidance action "${name}" is not registered (D-079).`);
  }
  return id;
}

/**
 * Files that still hold a primary without a registry entry. The count is
 * pinned, so an added primary fails `actions.test.ts` until it is registered.
 */
export const pendingPrimaries: readonly { file: string; count: number; reason: string }[] = [
  {
    file: "views/People.tsx",
    count: 11,
    reason: "People joins the pilot with its own flow census.",
  },
  {
    file: "views/Backups.tsx",
    count: 17,
    reason: "Backups has no scripted flow yet.",
  },
  {
    file: "views/BotSetup.tsx",
    count: 5,
    reason: "Bot setup follows the setup flow pilot; Repair access is its own confirm.",
  },
  {
    file: "views/Settings.tsx",
    count: 4,
    reason: "Settings follows the setup flow pilot.",
  },
  {
    file: "views/AuditLog.tsx",
    count: 2,
    reason: "The audit log has no scripted flow yet.",
  },
  {
    file: "views/Planner.tsx",
    count: 10,
    reason: "The planner joins the fill-in flow pilot.",
  },
];

/** The files whose primaries the scan reads. */
export const scannedViews: readonly string[] = [
  "views/MissionControl.tsx",
  "views/Setup.tsx",
  "views/Reveal.tsx",
  "FillInLauncher.tsx",
  "PublishDialog.tsx",
  "views/Blocks.tsx",
];

/**
 * The default, the menu, and the range of a duration action. The split button
 * reads them here, so a card cannot offer a length that the registry does not
 * name (D-098).
 */
export function durationOf(id: string): DurationSpec {
  const spec = actions.find((action) => action.id === id);
  if (
    spec?.durationDefault === undefined ||
    spec.alternatives === undefined ||
    spec.durationRange === undefined
  ) {
    throw new Error(`"${id}" is not a registered duration action.`);
  }
  return {
    defaultHours: spec.durationDefault,
    alternatives: spec.alternatives,
    range: spec.durationRange,
  };
}

/**
 * The components that those views render and that name a registered action
 * themselves (MSW-289: the deadline card is in mission/Queue.tsx). Their
 * literals count as rendered; their primaries are not the scan's subject.
 */
export const componentViews: readonly string[] = ["views/mission/Queue.tsx", "StopQueueDialog.tsx"];

/**
 * Primaries that run no host command: they open a view, close a dialog, move
 * the wizard one step, or change a local flag. The reason says which.
 */
export const passivePrimaries: readonly { file: string; action: string; reason: string }[] = [
  {
    file: "views/Setup.tsx",
    action: "continue-setup",
    reason: "Moves the wizard one step. It sends nothing to the engine.",
  },
  {
    file: "views/MissionControl.tsx",
    action: "first-run-next",
    reason: "Opens the view that the first-run step names. It sends nothing to the engine.",
  },
  {
    file: "views/MissionControl.tsx",
    action: "choose-new-deadline",
    reason: "Opens the deadline field. It sends nothing to the engine.",
  },
  {
    file: "views/Reveal.tsx",
    action: "open-event-setup",
    reason: "Opens the Setup view. It sends nothing to the engine.",
  },
  {
    file: "views/Reveal.tsx",
    action: "show-names",
    reason: "Shows the names on this screen. It is a local stream-safe flag.",
  },
];

/**
 * Primaries whose action id is an expression. The id is resolved at render and
 * fails there when it names neither list, so the view cannot dispatch a stray
 * string.
 */
export const dynamicPrimaries: readonly { file: string; reason: string }[] = [
  {
    file: "views/Setup.tsx",
    reason: "One button creates the event or saves the draft.",
  },
  {
    file: "FillInLauncher.tsx",
    reason: "One button sends one offer or starts the ordered list.",
  },
];
