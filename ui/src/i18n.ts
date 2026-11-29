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
    retry:
      "If the bot does not answer within a minute, you can run /swap join again.",
    timezone: "Set your timezone, for example {timezone}.",
    options:
      "Set tracks: how many other tracks you can edit, from {minimum} to 20. Your seed does not count.",
    strictOptions:
      "Set tracks: how many other tracks you can edit, from {minimum} to 20. A lower number blocks the schedule.",
    asyncOptions:
      "Leave tracks empty. The host sets how many tracks you can claim.",
    seedLabel:
      "Make one track from the starter pack and send it to the bot in a direct message before the seed deadline.",
    seedHelp: "A seed is a track you made. Round 1 is the seed round.",
    formats: "Allowed formats:",
    oneFormat: "Send every seed and edit as {format}.",
    templateFormat: "Your starter file sets the track format.",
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

/** "an .it file" or "a .mod file" (D-087). The engine has the same rule. */
export function formatPhrase(extension: string): string {
  const vowelSound =
    extension !== "mod" &&
    extension !== "669" &&
    "aefhilmnorsx".includes(extension.charAt(0));
  return `${vowelSound ? "an" : "a"} .${extension} file`;
}

/** The format line of the join card: one format, a list, or nothing. */
export function formatsLine(formats: string[]): string {
  if (formats.length === 1) {
    return format(messages.join.oneFormat, { format: formatPhrase(formats[0]) });
  }
  if (formats.length === 0) {
    return "";
  }
  return `${messages.join.formats} ${formats.map((item) => `.${item}`).join(", ")}`;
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
    `2. ${format(messages.join.timezone, { timezone: exampleTimezone })}`,
    `3. ${joinOptions(mode, exchangeRounds, handoffPolicy)}`,
    `4. ${messages.join.seedLabel} ${messages.join.seedHelp}`,
    formatsLine(formats),
    format(messages.join.size, { size: maxMib }),
    asyncMode ? messages.join.asyncNext : messages.join.next,
  ]
    .filter(Boolean)
    .join("\n");
}

/** Step 3 of the join card. The screen and the copied text share it. */
export function joinOptions(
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
  return format(options, { minimum });
}
