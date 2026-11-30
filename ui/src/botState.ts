import type { StatusTone } from "./components";
import type { BotHealth, WriterStatus } from "./types";

/**
 * One answer to "what is the bot doing" for every host surface (MSW-207).
 *
 * The inputs are the only three facts that decide it: whether a token is
 * stored, what the gateway says, and which computer holds the bot lock. The
 * top bar pill, the Settings connection row, and the Backups card render this
 * value and nothing else, so they cannot contradict each other.
 */
export type BotState = {
  kind:
    | "not-configured"
    | "online"
    | "connecting"
    | "locked-elsewhere"
    | "stopped"
    | "unknown";
  tone: StatusTone;
  /** The top-bar pill. */
  pill: string;
  /** The short chip word. */
  chip: string;
  /** One sentence that names what the bot does now. */
  detail: string;
};

export function botState({
  configured,
  bot,
  writer,
}: {
  configured: boolean;
  bot: BotHealth | null | undefined;
  writer?: WriterStatus | "unknown" | null;
}): BotState {
  if (!configured || bot?.status === "Not configured") {
    return {
      kind: "not-configured",
      tone: "muted",
      pill: "No bot",
      chip: "Not configured",
      detail: "Add the bot token to send offers and collect files.",
    };
  }
  // The lock holder decides who runs the bot. A stale gateway inside this app
  // cannot make "Bot ok" sit above "Another computer holds the bot lock".
  if (writer && writer !== "unknown" && writer.state === "foreign") {
    return {
      kind: "locked-elsewhere",
      tone: "warn",
      pill: "Bot elsewhere",
      chip: "Another computer",
      detail:
        "Another computer holds the bot lock and runs the bot. Offers wait until this computer takes over.",
    };
  }
  if (bot?.lock === "foreign") {
    return {
      kind: "locked-elsewhere",
      tone: "warn",
      pill: "Bot elsewhere",
      chip: "Another computer",
      detail:
        "Another computer holds the bot lock and runs the bot. Offers wait until this computer takes over.",
    };
  }
  if (bot?.lock === "lost") {
    return {
      kind: "stopped",
      tone: "warn",
      pill: "Bot stopped",
      chip: "Stopped",
      detail: "Another computer took over. The bot stopped on this computer.",
    };
  }
  if (bot?.lock === "free") {
    return {
      kind: "stopped",
      tone: "warn",
      pill: "Bot stopped",
      chip: "Stopped",
      detail: "No computer runs the bot. Choose Reconnect bot to start it.",
    };
  }
  if (bot?.lock === "unknown") {
    return {
      kind: "unknown",
      tone: "warn",
      pill: "Bot unknown",
      chip: "Unknown",
      detail: "The app cannot read the bot lock yet.",
    };
  }
  if (bot?.status === "Online") {
    return {
      kind: "online",
      tone: "ok",
      pill: "Bot ok",
      chip: "Online",
      detail: bot.detail,
    };
  }
  if (bot?.status === "Connecting" || bot?.status === "Reconnecting") {
    return {
      kind: "connecting",
      tone: "warn",
      pill: bot.status === "Connecting" ? "Bot connecting" : "Bot reconnecting",
      chip: bot.status,
      detail: bot.detail,
    };
  }
  if (bot?.status === "Offline") {
    return {
      kind: "stopped",
      tone: "danger",
      pill: "Bot offline",
      chip: "Offline",
      detail: bot.detail,
    };
  }
  return {
    kind: "unknown",
    tone: "muted",
    pill: "Checking",
    chip: "Unknown",
    detail: "The app is checking the bot.",
  };
}
