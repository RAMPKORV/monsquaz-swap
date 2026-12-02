// Field provenance (MSW-141, D-079, D-077).
//
// Every user-facing field declares how its value arrives. The six words are the
// D-077 justifications, not new vocabulary:
//
// - REMOVE: the field does not exist. The app already knows the value.
// - DERIVE: the app computes the value and shows it read-only.
// - DEFAULT: the app supplies a starting value. The host changes it with a
//   choice, never by typing a free value again.
// - CARRY: the caller carries the value from the object that was acted on. It
//   is shown, never entered.
// - PICK: the host picks one value from a list.
// - KEEP: the host types the value. The app cannot know it.
//
// Only PICK and KEEP render a free-text or choice control. DERIVE, DEFAULT and
// CARRY never render free text.
//
// `provenance.test.ts` reads every input, select, textarea and date-time widget
// in the views and fails when a field has no entry here, when an entry names no
// control in the code, or when an entry's provenance and control disagree. To
// add a field, add its `data-field` attribute to the element and its entry here.

export type Provenance = "REMOVE" | "DERIVE" | "DEFAULT" | "CARRY" | "PICK" | "KEEP";

/**
 * The control that renders the field. The scan reads the element: `text` is a
 * free-text input or a textarea, and `choice` is a select, radio, checkbox, or
 * date-time picker.
 */
export type Control = "text" | "choice";

export type FieldSpec = {
  /** The stable id in the `data-field` attribute. */
  id: string;
  provenance: Provenance;
  control: Control;
  /** True when the element is disabled or read-only in every state. */
  readOnly?: boolean;
  /** Where the value comes from, in one sentence. */
  source: string;
  /** The file that renders the field, relative to ui/src. */
  file: string;
};

export const fields: readonly FieldSpec[] = [
  // Setup: the create path and its Advanced disclosure.
  {
    id: "event-name",
    provenance: "KEEP",
    control: "text",
    source: "The host names the event. The app cannot know the name.",
    file: "views/Setup.tsx",
  },
  {
    id: "rounds",
    provenance: "KEEP",
    control: "text",
    source:
      "The host may set the editing rounds. The participants and the size preset only suggest a value.",
    file: "views/Setup.tsx",
  },
  {
    id: "handoff-policy",
    provenance: "PICK",
    control: "choice",
    source: "The host picks one of two participation policies.",
    file: "views/Setup.tsx",
  },
  {
    id: "visibility",
    provenance: "PICK",
    control: "choice",
    source: "The host picks who sees the schedule.",
    file: "views/Setup.tsx",
  },
  {
    id: "fill-in-flow",
    provenance: "PICK",
    control: "choice",
    source: "The host picks how the bot offers a track that no one can take.",
    file: "views/Setup.tsx",
  },
  {
    id: "fill-in-claim-window",
    provenance: "KEEP",
    control: "text",
    source: "The host tunes the claim window. The default is 6 hours.",
    file: "views/Setup.tsx",
  },
  {
    id: "fill-in-window",
    provenance: "KEEP",
    control: "text",
    source: "The host tunes the fill-in edit window. The default is 24 hours.",
    file: "views/Setup.tsx",
  },
  {
    id: "claim-window",
    provenance: "KEEP",
    control: "text",
    source: "The host tunes the async claim window. The default is 24 hours.",
    file: "views/Setup.tsx",
  },
  {
    id: "round-window",
    provenance: "KEEP",
    control: "text",
    source: "The host tunes the round window. The default is 72 hours.",
    file: "views/Setup.tsx",
  },
  {
    id: "quiet-start",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the first quiet hour from the 24 hours of the day.",
    file: "views/Setup.tsx",
  },
  {
    id: "quiet-end",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the last quiet hour from the 24 hours of the day.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-songs",
    provenance: "KEEP",
    control: "text",
    source: "The host sets the expected track count before the participants are fixed.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-claims",
    provenance: "KEEP",
    control: "text",
    source: "The host sets the claim cap for an async event.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-release",
    provenance: "KEEP",
    control: "text",
    source: "The host types the first daily batch time in the 24-hour form.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-expiry-protection",
    provenance: "PICK",
    control: "choice",
    source: "The host picks what an expired offer does.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-reoffer",
    provenance: "PICK",
    control: "choice",
    source: "The host picks when the app can offer an expired track again.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-claim-reminder",
    provenance: "PICK",
    control: "choice",
    source: "The host picks when the claim reminder arrives.",
    file: "views/Setup.tsx",
  },
  {
    id: "async-claim-reminder-custom",
    provenance: "KEEP",
    control: "text",
    source: "The host types the custom reminder hour after picking Custom hours.",
    file: "views/Setup.tsx",
  },
  {
    id: "pack-type",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the starter pack type.",
    file: "views/Setup.tsx",
  },
  {
    id: "group-mode",
    provenance: "PICK",
    control: "choice",
    source: "The host picks where the group shape comes from.",
    file: "views/Setup.tsx",
  },
  {
    id: "rotation",
    provenance: "PICK",
    control: "choice",
    source: "The host picks what moves when a group phase ends.",
    file: "views/Setup.tsx",
  },
  {
    id: "group-count",
    provenance: "KEEP",
    control: "text",
    source: "The host sets the group count in Manual mode. Otherwise the planner derives it.",
    file: "views/Setup.tsx",
  },
  {
    id: "group-size",
    provenance: "KEEP",
    control: "text",
    source: "The host sets the group size in Manual mode. Otherwise the planner derives it.",
    file: "views/Setup.tsx",
  },
  {
    id: "cadence",
    provenance: "PICK",
    control: "choice",
    source: "The host picks when the groups rotate.",
    file: "views/Setup.tsx",
  },
  {
    id: "locked-round-window",
    provenance: "KEEP",
    control: "text",
    source: "The host sets the new round window and records why it changes.",
    file: "views/Setup.tsx",
  },
  {
    id: "locked-round-reason",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the reason that the event log records.",
    file: "views/Setup.tsx",
  },
  {
    id: "locked-quiet-start",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the first quiet hour of the new round length.",
    file: "views/Setup.tsx",
  },
  {
    id: "locked-quiet-end",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the last quiet hour of the new round length.",
    file: "views/Setup.tsx",
  },

  // Mission control: the dialogs that carry a deadline.
  {
    id: "seed-deadline",
    provenance: "DEFAULT",
    control: "choice",
    source: "The app starts 1 week ahead. The host picks another date and time.",
    file: "views/MissionControl.tsx",
  },
  {
    id: "seed-deadline-move",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the new seed deadline.",
    file: "views/MissionControl.tsx",
  },
  {
    id: "move-round-deadline",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the new round deadline.",
    file: "views/MissionControl.tsx",
  },

  // The fill-in launcher.
  {
    id: "fill-in-search",
    provenance: "KEEP",
    control: "text",
    source: "The host types part of a name to narrow the eligible list.",
    file: "FillInLauncher.tsx",
  },
  {
    id: "fill-in-due-choice",
    provenance: "DEFAULT",
    control: "choice",
    source: "The app offers the round deadline or the edit window, whichever is later.",
    file: "FillInLauncher.tsx",
  },
  {
    id: "fill-in-due-custom",
    provenance: "PICK",
    control: "choice",
    source: "The host picks another due time after choosing Custom time.",
    file: "FillInLauncher.tsx",
  },

  // The reveal.
  {
    id: "reveal-title",
    provenance: "KEEP",
    control: "text",
    source: "The host names the final track. The app cannot know the title.",
    file: "views/Reveal.tsx",
  },
  {
    id: "comment-author",
    provenance: "PICK",
    control: "choice",
    source:
      "The host picks the person that the comment is attributed to. The field starts on Host (you).",
    file: "views/Reveal.tsx",
  },
  {
    id: "album-link",
    provenance: "KEEP",
    control: "text",
    source: "The host pastes the album link only when the ZIP is too large for the channel.",
    file: "PublishDialog.tsx",
  },
  {
    id: "extend-custom-hours",
    provenance: "KEEP",
    control: "text",
    source:
      "The host types a length only when no length in the menu fits. The default and the menu need no typing (D-098).",
    file: "components/SplitButton.tsx",
  },
  {
    id: "comment-kind",
    provenance: "PICK",
    control: "choice",
    source: "The host picks a comment or a questionnaire answer.",
    file: "views/Reveal.tsx",
  },
  {
    id: "reveal-comment",
    provenance: "KEEP",
    control: "text",
    source: "The host types the comment or the answer.",
    file: "views/Reveal.tsx",
  },
  {
    id: "blocker-action",
    provenance: "PICK",
    control: "choice",
    source: "The host picks one action for the blocked turn from the row menu.",
    file: "views/Reveal.tsx",
  },

  // The publish dialog.
  {
    id: "publish-title",
    provenance: "KEEP",
    control: "text",
    source: "The host names an untitled track before the reveal publishes it.",
    file: "PublishDialog.tsx",
  },

  // D-110: the ban dialog and the block-in-advance dialog share these fields.
  // The person of a ban is carried from the row, so the ban asks no account.
  {
    id: "block-scope",
    provenance: "PICK",
    control: "choice",
    source:
      "The host picks this event or every event. A ban starts on this event; a block in advance starts on every event.",
    file: "views/Blocks.tsx",
  },
  {
    id: "block-credit",
    provenance: "PICK",
    control: "choice",
    source: "The host picks the credit for a person in the event. It starts on keeping the name.",
    file: "views/Blocks.tsx",
  },
  {
    id: "block-note",
    provenance: "KEEP",
    control: "text",
    source: "The host may type a host-only note. The app cannot know it.",
    file: "views/Blocks.tsx",
  },
  {
    id: "block-member",
    provenance: "PICK",
    control: "choice",
    source: "The host picks a member of the Discord server from the bot's member list.",
    file: "views/Blocks.tsx",
  },
  {
    id: "block-account",
    provenance: "KEEP",
    control: "text",
    source:
      "The host pastes an ID, a mention, or a profile link for a person who is not in the server. The app cannot know it.",
    file: "views/Blocks.tsx",
  },
];

const byId = new Map(fields.map((field) => [field.id, field]));

/** The entry for a field id. An unknown id fails where the field renders. */
export function fieldSpec(id: string): FieldSpec {
  const spec = byId.get(id);
  if (!spec) {
    throw new Error(`The field "${id}" has no provenance entry (D-079).`);
  }
  if (spec.provenance === "REMOVE") {
    throw new Error(`The field "${id}" is REMOVE and must not render (D-077).`);
  }
  return spec;
}

/**
 * Files that still hold a field without provenance. The count is pinned, so an
 * added field fails `provenance.test.ts` until it is registered or its flow
 * joins the pilot. Remove a line when the file needs no pending entry.
 */
export const pendingFields: readonly { file: string; count: number; reason: string }[] = [
  {
    file: "views/People.tsx",
    count: 10,
    reason: "People joins the pilot with its own flow census.",
  },
  {
    file: "views/Backups.tsx",
    count: 2,
    reason: "Backups has no scripted flow yet.",
  },
  {
    file: "views/BotSetup.tsx",
    count: 9,
    reason: "Bot setup follows the setup flow pilot.",
  },
  {
    file: "views/Settings.tsx",
    count: 3,
    reason: "Settings follows the setup flow pilot.",
  },
  {
    file: "views/AuditLog.tsx",
    count: 2,
    reason: "The audit log has no scripted flow yet.",
  },
  {
    file: "views/Planner.tsx",
    count: 1,
    reason: "The planner edit control joins the fill-in flow pilot.",
  },
];

/**
 * Field elements whose `data-field` is an expression. The value is resolved at
 * render, so the scan cannot read it here; the count is pinned so an added one
 * fails until it is recorded.
 */
export const dynamicFields: readonly { file: string; count: number; reason: string }[] = [
  {
    file: "views/Setup.tsx",
    count: 1,
    reason: "HourOfDayField stamps the field id that its caller names.",
  },
];

/** Files that the provenance scan reads. */
export const scannedFiles: readonly string[] = [
  "views/Setup.tsx",
  "views/MissionControl.tsx",
  "views/Reveal.tsx",
  "FillInLauncher.tsx",
  "PublishDialog.tsx",
  "components/SplitButton.tsx",
  "views/Blocks.tsx",
];
