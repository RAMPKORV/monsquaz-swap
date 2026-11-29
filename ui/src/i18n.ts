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
    commandLabel: "In the server, run /swap join.",
    command: "/swap join",
    retry: "If the bot does not answer within a minute, run /swap join again.",
    options:
      "Set timezone (for example {timezone}). Set tracks to how many other tracks you will edit, from {minimum} to 20. Your seed does not count.",
    strictOptions:
      "Set timezone (for example {timezone}). Set tracks to how many other tracks you will edit, from {minimum} to 20. A lower number blocks the schedule.",
    asyncOptions:
      "Set timezone (for example {timezone}). Leave tracks empty: the host sets how many tracks you claim.",
    seedLabel:
      "Make one track from the starter pack and send it to the bot in a direct message before the seed deadline.",
    seedHelp: "A seed is a track you made. Round 1 is the seed round.",
    formats: "Allowed formats:",
    size: "Maximum size: {size} MiB.",
    next: "The host closes the seed round, locks the roster, and opens the exchange rounds.",
    asyncNext:
      "The host closes seed intake, locks the roster, and opens the queue.",
    copy: "Copy join instructions",
    copied: "Join instructions copied.",
    copyFailed: "Could not copy. Select the text below and copy it.",
    copyFallback: "Select this text and copy it:",
    closed:
      "The roster is locked. These are the instructions this event used.",
    open: "Join phase open",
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

export function joinInstructions(
  exampleTimezone: string,
  formats: string[],
  maxMib: number,
  mode: "Classic" | "Async" = "Classic",
  exchangeRounds = 0,
  handoffPolicy: "Strict" | "Flexible" = "Strict",
): string {
  const asyncMode = mode === "Async";
  return [
    messages.join.intro,
    `1. ${messages.join.commandLabel} ${messages.join.retry}`,
    `2. ${joinOptions(exampleTimezone, mode, exchangeRounds, handoffPolicy)}`,
    `3. ${messages.join.seedLabel} ${messages.join.seedHelp}`,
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
