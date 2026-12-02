import type { StatusTone } from "./components";
import type { BotHealth, GatewayStatus, WriterStatus } from "./types";

/**
 * One answer to "what is the bot doing" for every host surface (MSW-207,
 * MSW-228).
 *
 * The inputs are the only facts that decide it: a stored token, a restore that
 * stopped the bot, the writer lock, and the gateway health. The top bar pill,
 * the Settings chip and bot row, and the Backups card render this value, so
 * they cannot say "Not connected" and "Connected to Discord" at the same time.
 */
export type BotState = {
  kind:
    | "not-configured"
    | "restored-no-token"
    | "restored"
    | "locked-elsewhere"
    | "taken-over"
    | "stopped"
    | "unknown"
    | "online"
    | "connecting"
    | "reconnecting"
    | "rejected-key"
    | "offline";
  tone: StatusTone;
  /** The top-bar pill. */
  pill: string;
  /** The short chip word. */
  chip: string;
  /**
   * One sentence that says what the bot does now. It never names a control:
   * each surface names the control it shows (MSW-252).
   */
  detail: string;
};

/** Discord refused the key: a new key is the only fix, never a retry. */
function rejectedKey(gateway?: GatewayStatus): boolean {
  return /rejected the bot (key|token)/i.test(gateway?.lastError ?? "");
}

/**
 * The polled mission snapshot carries the bot health the host last read. The
 * settings copy is loaded once, so this is the fact that must drive the pill
 * and the Bot card (MSW-236).
 */
export function gatewayFromBotHealth(health: BotHealth): GatewayStatus {
  if (health.status === "Online") {
    return {
      state: "online",
      attempt: 0,
      lastError: null,
      connectedAt: null,
      handlerErrors: 0,
    };
  }
  const attempt = Number.parseInt(/attempt (\d+)/i.exec(health.detail)?.[1] ?? "", 10);
  return {
    state:
      health.status === "Connecting"
        ? "starting"
        : health.status === "Reconnecting"
          ? "reconnecting"
          : "failed",
    attempt: Number.isFinite(attempt) ? attempt : 0,
    lastError: health.status === "Not configured" ? null : health.detail,
    connectedAt: null,
    handlerErrors: 0,
  };
}

export function botState({
  configured,
  restored,
  writer,
  gateway,
  messageContentIntent,
}: {
  configured: boolean;
  restored: boolean;
  writer?: WriterStatus | "unknown" | null;
  gateway?: GatewayStatus;
  /**
   * False only when Discord said the bot lacks "Message Content Intent".
   * Undefined is an older save the app never read, so it stays quiet.
   */
  messageContentIntent?: boolean;
}): BotState {
  if (!configured) {
    return restored
      ? {
          kind: "restored-no-token",
          tone: "warn",
          pill: "No bot key",
          chip: "No bot key",
          detail:
            "The restore stopped the bot. This computer has no bot key. Add the bot key to start it and check its messages.",
        }
      : {
          kind: "not-configured",
          tone: "muted",
          pill: "No bot",
          chip: "Not configured",
          detail: "Add the bot key to send offers and collect files.",
        };
  }
  // The lock holder decides who runs the bot. A stale gateway inside this app
  // cannot make "Bot ok" sit above "Another computer runs the bot".
  if (writer === "unknown") {
    return {
      kind: "unknown",
      tone: "warn",
      pill: "Bot unknown",
      chip: "Unknown",
      detail: "The app could not check which computer runs the bot.",
    };
  }
  if (writer?.state === "foreign") {
    return {
      kind: "locked-elsewhere",
      tone: "warn",
      pill: "Bot elsewhere",
      chip: "Another computer",
      detail: "Another computer runs the bot. This computer does not send messages.",
    };
  }
  if (restored) {
    return {
      kind: "restored",
      tone: "warn",
      pill: "Bot stopped",
      chip: "Stopped",
      detail: "The restore stopped the bot. Start it again to send offers and collect files.",
    };
  }
  if (writer?.lostLockAt) {
    return {
      kind: "taken-over",
      tone: "warn",
      pill: "Bot stopped",
      chip: "Stopped",
      detail: "Another computer took over the bot. The bot stopped on this computer.",
    };
  }
  // A rejected key never heals by reconnecting, so it is its own state.
  if (gateway?.state !== "online" && rejectedKey(gateway)) {
    return {
      kind: "rejected-key",
      tone: "danger",
      pill: "Bot key rejected",
      chip: "Key rejected",
      detail: "Discord rejected the bot key. The bot cannot start with this key.",
    };
  }
  if (writer?.state === "free") {
    return {
      kind: "stopped",
      tone: "muted",
      pill: "Bot stopped",
      chip: "Stopped",
      detail: "No computer runs the bot.",
    };
  }
  if (gateway?.state === "online") {
    if (messageContentIntent === false) {
      // The gateway is up, but the bot reads every DM as empty. "Bot ok"
      // would be false (cold-start review, cycle 5).
      return {
        kind: "online",
        tone: "warn",
        pill: "Bot needs setup",
        chip: "Needs message intent",
        detail:
          "The bot is connected, but Discord does not let it read message text. Turn on Message Content Intent in the Discord Developer Portal, then reconnect the bot.",
      };
    }
    return {
      kind: "online",
      // A resting state: neutral text with its icon, never green (rule 13).
      tone: "muted",
      pill: "Bot ok",
      chip: "Connected",
      detail: `Connected to Discord.${gateway.attempt > 0 ? ` Connected after ${gateway.attempt} ${gateway.attempt === 1 ? "retry" : "retries"}.` : ""}`,
    };
  }
  if (gateway?.state === "starting") {
    return {
      kind: "connecting",
      tone: "warn",
      pill: "Bot connecting",
      chip: "Connecting",
      detail: "The bot is starting.",
    };
  }
  if (gateway?.state === "reconnecting") {
    return {
      kind: "reconnecting",
      tone: "warn",
      pill: "Bot reconnecting",
      chip: "Reconnecting",
      detail: `Reconnecting, attempt ${gateway.attempt}. Offers and replies wait until the bot is back.${
        gateway.lastError ? ` ${gateway.lastError}.` : ""
      }`,
    };
  }
  return {
    kind: "offline",
    tone: "danger",
    pill: "Bot offline",
    chip: "Offline",
    detail: `${gateway?.lastError ? `${gateway.lastError}. ` : ""}The bot is not running.`,
  };
}
