// Message catalog and locale helpers.
//
// The catalog starts with the new host-facing strings. Move more strings here
// as screens are localized. Use `format` for values and `plural` for counts.
// Do not build sentences by joining translated fragments.

export const messages = {
  /** The one host privacy line. Every screen uses it. */
  privacy:
    "Anonymous to participants until the reveal. You can see who made what.",
  join: {
    title: "Invite participants",
    detail:
      "Send these instructions in the server before you lock the roster.",
    intro: "Join the swap:",
    commandLabel: "Run /swap join in the server.",
    /** On screen the code box shows the command, so the words do not repeat it. */
    commandLead: "Run this in the server:",
    retryShort: "Run it again if the bot does not answer within a minute.",
    command: "/swap join",
    retry:
      "If the bot does not answer within a minute, you can run /swap join again.",
    options:
      "The bot then asks in your DMs how many tracks you will edit ({minimum}–20) and your timezone. Press a button to answer.",
    strictOptions:
      "The bot then asks in your DMs how many tracks you will edit ({minimum}–20) and your timezone. Press a button to answer.",
    asyncOptions:
      "The bot then asks in your DMs for your timezone. Press a button to answer. The host sets how many tracks you claim.",
    seedLabel:
      "Make one track from the starter pack. Send it to the bot in a direct message before the seed deadline.",
    formats: "Allowed formats:",
    size: "Maximum size: {size} MB.",
    next: "The swap starts when the host closes joining. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    asyncNext:
      "The swap starts when seed intake closes. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    copy: "Copy join instructions",
    copied: "Join instructions copied.",
    copyFailed: "Could not copy. Select the text below and copy it.",
    copyFallback: "Select this text and copy it:",
    closed:
      "The roster is locked. These are the instructions this event used.",
    closedDetail: "These are the formats this event used.",
    open: "Joining is open",
    preview: "Draft preview",
    previewHelp:
      "Create the event first. Then copy the instructions on mission control.",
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
} as const;

export type MessageValues = Record<string, string | number>;

export function format(template: string, values: MessageValues): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) => {
    const value = values[key];
    return value === undefined ? match : String(value);
  });
}

export function plural(
  count: number,
  one: string,
  other: string,
  locale = "en",
): string {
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

export function joinInstructions(
  exampleTimezone: string,
  formats: string[],
  maxMib: number,
  mode: "Classic" | "Async" = "Classic",
  exchangeRounds = 0,
  handoffPolicy: "Strict" | "Flexible" = "Strict",
  /** The gateway answers now, so retrying the command would join twice. */
  botOnline = false,
): string {
  const asyncMode = mode === "Async";
  return [
    messages.join.intro,
    `1. ${messages.join.commandLabel}${
      botOnline ? "" : ` ${messages.join.retry}`
    }`,
    `2. ${joinOptions(exampleTimezone, mode, exchangeRounds, handoffPolicy)}`,
    `3. ${messages.join.seedLabel}`,
    `${messages.join.formats} ${formats.map((item) => `.${item}`).join(", ")}`,
    format(messages.join.size, { size: maxMib }),
    asyncMode ? messages.join.asyncNext : messages.join.next,
  ].join("\n");
}

/** Step 2 of the join card. The screen and the copied text share it. */
export function joinOptions(
  exampleTimezone: string,
  mode: "Classic" | "Async" = "Classic",
  exchangeRounds = 0,
  handoffPolicy: "Strict" | "Flexible" = "Strict",
): string {
  const minimum = Math.max(1, exchangeRounds);
  const options =
    mode === "Async"
      ? messages.join.asyncOptions
      : handoffPolicy === "Strict" && exchangeRounds > 0
        ? messages.join.strictOptions
        : messages.join.options;
  return format(options, { timezone: exampleTimezone, minimum });
}
