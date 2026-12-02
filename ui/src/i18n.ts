// Message catalog and locale helpers.
//
// The catalog starts with the new host-facing strings. Move more strings here
// as screens are localized. Use `format` for values and `plural` for counts.
// Do not build sentences by joining translated fragments.

export const messages = {
  /** The one host privacy line. Every screen uses it. */
  privacy: "Anonymous to participants until the reveal. You can see who made what.",
  join: {
    title: "Invite participants",
    detail: "Send these instructions in the server while joining is open.",
    intro: "Join the swap:",
    commandLabel: "Run /swap join in the server.",
    /** On screen the code box shows the command, so the words do not repeat it. */
    commandLead: "Run this in the server:",
    retryShort: "Run it again if the bot does not answer within a minute.",
    command: "/swap join",
    retry: "If the bot does not answer within a minute, you can run /swap join again.",
    options:
      "The bot then sends your starter pack and says how many tracks you can edit. The /swap join command needs no numbers.",
    asyncOptions:
      "The bot then sends your starter pack. The host sets how many tracks you claim. Press Change timezone in /swap status for quiet hours.",
    seedLabel:
      "Make one track from the starter pack. Send it to the bot in a direct message before the seed deadline.",
    formats: "Allowed formats:",
    size: "Maximum size: {size} MB.",
    /**
     * MSW-284: the seen ledger merges only after the host links a second
     * account, so the join card must say that a second account is not
     * automatic.
     */
    samePerson:
      "A second account counts as you only after the host links it. Ask the host before you join with another account.",
    next: "The host closes joining, builds the schedule, and opens Round 2. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    asyncNext:
      "The swap starts when seed intake closes. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    copy: "Copy join instructions",
    copied: "Join instructions copied.",
    copyFailed: "Could not copy. Select the text below and copy it.",
    copyFallback: "Select this text and copy it:",
    closed: "The participants are fixed. Nobody can join now.",
    closedDetail: "Nobody can join now. These are the formats this event used.",
    open: "Joining is open",
    preview: "Draft preview",
    previewHelp: "Create the event first. Then copy the instructions on mission control.",
  },
  /**
   * The message the bot sends with the starter pack. The setup review
   * previews it, so the host can check what each person receives.
   */
  pack: {
    preview: "Preview the pack message",
    previewDetail: "The bot sends this message with the starter pack.",
  },
  /**
   * One definition per domain term that the UI shows (MSW-166). The `<Term>`
   * component and the help pages read this map, so the words cannot drift.
   * One sentence, at most 25 words, ASD-STE100.
   */
  terms: {
    pack: {
      label: "Starter pack",
      definition: "The set of tracks the host shares so each person can make a seed.",
    },
    seed: {
      label: "Seed",
      definition: "The first track a person makes. It starts one chain of edits.",
    },
    round: {
      label: "Round",
      definition: "One turn of edits for every person. Each track then moves to the next person.",
    },
    claimCap: {
      label: "Claim cap",
      definition: "The most tracks one person can claim during the event.",
    },
    reveal: {
      label: "Reveal",
      definition: "The host action that publishes the titles, the credits, and the album.",
    },
    hole: {
      label: "Empty spot",
      definition: "A turn with no person. The host can appoint a fill-in.",
    },
    fillIn: {
      label: "Fill-in",
      definition: "A person who takes a turn that nobody else could take.",
    },
    queue: {
      label: "Queue",
      definition: "The async list of tracks that wait for a person to claim them.",
    },
    batch: {
      label: "Batch",
      definition:
        "One group of offers that the bot sends. An async event sends two batches on a release day.",
    },
  },
  planner: {
    warnings: "{count} {label} to review",
    warning: "note",
    warningsPlural: "notes",
  },
  reveal: {
    comments: "{count} {label}",
    comment: "comment",
    commentsPlural: "comments",
  },
  /**
   * Host next-step copy (MSW-176, D-079). `copy.ts` owns the state-to-action
   * mapping and names these keys. A state with a primary action has one
   * `label` and one `change`; a state without one has only its message.
   */
  copy: {
    lock: {
      message: "Close joining locks the participants. Then build the schedule.",
      label: "Close joining",
      change: "locks the participants; you then build the schedule",
    },
    waitSeeds: {
      message: "Nothing needs you. The seed round is open.",
    },
    start: {
      message: "The participants are fixed. Lock the schedule when it is ready; then open Round 2.",
      label: "Lock the schedule",
      change: "locks the schedule; Round 2 opens next",
    },
    openRound: {
      message: "{round} is ready. Open it when you are.",
      label: "Open Round {round}",
      change: "opens the round for {people} people",
    },
    openEmpty: {
      message: "{tracks} will stay empty.",
      label: "Open Round {round}",
      change: "opens the round; {tracks} stay empty",
    },
    revealMap: {
      message: "Map the reveal channel before you reveal the event.",
      label: "Map the reveal channel",
      change: "saves the reveal channel so the reveal can post",
    },
    reveal: {
      message: "Every round is complete. Reveal the event when you are.",
      label: "Reveal event",
      change: "publishes the titles, the credits, and the album",
    },
    working: {
      message: "Nothing needs you.",
    },
  },
  /**
   * What a registered action changes (MSW-141). The action registry in
   * ui/src/contract/actions.ts reads these keys, so a primary names its
   * consequence in one place.
   */
  actions: {
    createEvent: "creates the event and opens its setup",
    saveEventSettings: "saves these settings for the current event",
    startAnotherEvent: "creates a new event from these values",
    openSeedRound: "opens the seed round for the participants",
    reopenSeedRound: "reopens seed intake until the new deadline",
    passTrack: "passes the track on unchanged and cannot be undone",
    extendSeedDeadline: "moves the seed deadline",
    moveRoundDeadline: "moves the deadline for everyone editing",
    markTurnMissed: "ends this turn and records a missed turn",
    extendTurnDeadline: "moves the deadline by the length you choose",
    resumeEvent: "continues the event, and every held deadline moves by the pause",
    restoreParticipant: "puts the person back in the event and keeps their history",
    offerFillIn: "offers the track to one person",
    startFillInList: "offers the track down your list",
    passFillIn: "keeps the track unchanged and closes its turn",
    redactComment: "removes the comment from the reveal and the album",
    banParticipant: "removes the person from the event and blocks them from joining again",
    blockPerson: "stops the person from joining your swaps",
    unblockPerson: "lets the person join again",
  },
} as const;

export type MessageValues = Record<string, string | number>;

/** The dot paths to every string in `messages` (D-079: catalog by key). */
type MessagePaths<T> = {
  [K in keyof T & string]: T[K] extends string ? K : `${K}.${MessagePaths<T[K]>}`;
}[keyof T & string];
export type MessageKey = MessagePaths<typeof messages>;

export function format(template: string, values: MessageValues): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) => {
    const value = values[key];
    return value === undefined ? match : String(value);
  });
}

/** The words at a catalog key. A wrong key fails here, not on the screen. */
export function messageText(key: MessageKey, values: MessageValues = {}): string {
  let node: unknown = messages;
  for (const part of key.split(".")) {
    node =
      typeof node === "object" && node !== null
        ? (node as Record<string, unknown>)[part]
        : undefined;
  }
  if (typeof node !== "string") {
    throw new Error(`Message key ${key} is not a string.`);
  }
  return format(node, values);
}

export function plural(count: number, one: string, other: string, locale = "en"): string {
  return new Intl.PluralRules(locale).select(count) === "one" ? one : other;
}

/** A count and its noun: "1 late seed", "2 late seeds" (MSW-207). */
export function countOf(
  count: number,
  one: string,
  other: string = `${one}s`,
  locale = "en",
): string {
  return `${count} ${plural(count, one, other, locale)}`;
}

/** Step 2's first sentence, by what the host actually sends. */
export function joinPackLine(
  packType: "Module template + samples" | "Samples only" | "Reference track" | "None",
): string {
  switch (packType) {
    case "Module template + samples":
      return "The bot then sends your starter pack";
    case "Samples only":
      return "The bot then sends the sample pack";
    case "Reference track":
      return "The bot then sends the reference track";
    case "None":
      return "The bot then says how many tracks you can edit";
  }
}

/** Step 3: what to make, by pack type. */
export function joinSeedLine(
  packType: "Module template + samples" | "Samples only" | "Reference track" | "None",
): string {
  switch (packType) {
    case "Module template + samples":
      return "Make one track from the starter pack. Send it to the bot in a direct message before the seed deadline.";
    case "Samples only":
      return "Make one track from the samples. Send it to the bot in a direct message before the seed deadline.";
    case "Reference track":
      return "Make one track in the style of the reference track. Do not use its audio. Send it to the bot in a direct message before the seed deadline.";
    case "None":
      return "Make one track. Send it to the bot in a direct message before the seed deadline.";
  }
}

export function joinInstructions(
  exampleTimezone: string,
  formats: string[],
  maxMib: number,
  mode: "Classic" | "Async" = "Classic",
  exchangeRounds = 0,
  handoffPolicy: "Strict" | "Flexible" = "Strict",
  /** The gateway answers now, so retrying the command would join twice. */
  botOnline = false,
  packType:
    | "Module template + samples"
    | "Samples only"
    | "Reference track"
    | "None" = "Module template + samples",
): string {
  const asyncMode = mode === "Async";
  return [
    messages.join.intro,
    `1. ${messages.join.commandLabel}${botOnline ? "" : ` ${messages.join.retry}`}`,
    `2. ${joinOptions(exampleTimezone, mode, exchangeRounds, handoffPolicy, packType)}`,
    `3. ${joinSeedLine(packType)}`,
    `${messages.join.formats} ${formats.map((item) => `.${item}`).join(", ")}`,
    format(messages.join.size, { size: maxMib }),
    messages.join.samePerson,
    asyncMode ? messages.join.asyncNext : messages.join.next,
  ].join("\n");
}

/** Step 2 of the join card. The screen and the copied text share it. */
export function joinOptions(
  exampleTimezone: string,
  mode: "Classic" | "Async" = "Classic",
  _exchangeRounds = 0,
  _handoffPolicy: "Strict" | "Flexible" = "Strict",
  packType:
    | "Module template + samples"
    | "Samples only"
    | "Reference track"
    | "None" = "Module template + samples",
): string {
  const packLine = joinPackLine(packType);
  const options =
    mode === "Async"
      ? `${packLine}. The host sets how many tracks you claim. Press Change timezone in /swap status for quiet hours.`
      : `${packLine} and says how many tracks you can edit. The /swap join command needs no numbers.`;
  return format(options, { timezone: exampleTimezone });
}
