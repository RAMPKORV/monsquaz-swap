// Message catalog and locale helpers.
//
// The catalog starts with the new host-facing strings. Move more strings here
// as screens are localized. Use `format` for values and `plural` for counts.
// Do not build sentences by joining translated fragments.

export const messages = {
  join: {
    title: "Invite participants",
    detail:
      "Send these instructions in the server before you lock the roster.",
    intro: "Join the swap:",
    commandLabel: "In the server, run /swap join.",
    command: "/swap join",
    options:
      "Choose your timezone (for example {timezone}) and max_handoffs (the number of exchange tracks you will edit, 1 to 40). The seed is not an edit.",
    asyncOptions:
      "Choose your timezone (for example {timezone}). The host sets the number of tracks you claim. You do not choose the claim cap. The seed is not an edit.",
    seedLabel:
      "Make one track from the host pack and send it to the bot in a direct message before the seed deadline.",
    seedHelp: "A seed is a track you made. Round 1 is the seed round.",
    asyncSeedHelp: "A seed is a track you made. Seed intake is the first step.",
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

export function formatDateTime(
  seconds: number,
  timezone: string,
  options: Intl.DateTimeFormatOptions = {},
): string {
  return new Intl.DateTimeFormat("en", {
    timeZone: timezone,
    dateStyle: "medium",
    timeStyle: "short",
    ...options,
  }).format(new Date(seconds * 1000));
}

export function seedInstruction(
  packType: "template_samples" | "samples_only" | "reference_track" | "none",
  packAvailable = true,
  mode: "Classic" | "Async" = "Classic",
): string {
  const base =
    packType === "none" || !packAvailable
      ? "Make one track and send it to the bot"
      : packType === "samples_only"
        ? "Make one track with the host samples and send it to the bot"
        : packType === "reference_track"
          ? "Make one track in the style of the host reference track and send it to the bot"
          : "Make one track from the host pack and send it to the bot";
  const when =
    mode === "Async" ? "before the host closes seed intake" : "before the seed deadline";
  return `${base} in a direct message ${when}.`;
}

export function joinInstructions(
  exampleTimezone: string,
  formats: string[],
  maxMib: number,
  mode: "Classic" | "Async" = "Classic",
  packType: "template_samples" | "samples_only" | "reference_track" | "none" = "template_samples",
  packAvailable = true,
): string {
  const asyncMode = mode === "Async";
  const seed = seedInstruction(packType, packAvailable, mode);
  return [
    messages.join.intro,
    `1. ${messages.join.commandLabel}`,
    `2. ${format(
      asyncMode ? messages.join.asyncOptions : messages.join.options,
      { timezone: exampleTimezone },
    )}`,
    `3. ${seed} ${asyncMode ? messages.join.asyncSeedHelp : messages.join.seedHelp}`,
    `${messages.join.formats} ${formats.map((item) => `.${item}`).join(", ")}`,
    format(messages.join.size, { size: maxMib }),
    asyncMode ? messages.join.asyncNext : messages.join.next,
  ].join("\n");
}
