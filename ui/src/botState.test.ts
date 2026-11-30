import { describe, expect, it } from "vitest";
import { botState } from "./botState";
import type { BotHealth, WriterStatus } from "./types";

const online: BotHealth = {
  status: "Online",
  label: "Monsquaz Bot",
  detail: "Connected to Discord. Offers and receipts can leave the outbox.",
  lastSeen: "27 Nov, 19:59",
};
const offline: BotHealth = {
  status: "Offline",
  label: "Monsquaz Bot",
  detail: "Discord rejected the bot token. Offers and receipts wait in the outbox.",
  lastSeen: null,
};
const own: WriterStatus = { state: "own", heartbeatAt: 1, lostLockAt: null };
const foreign: WriterStatus = {
  state: "foreign",
  heartbeatAt: 1,
  lostLockAt: null,
};

describe("botState", () => {
  it("says no bot when no token is stored", () => {
    const state = botState({ configured: false, bot: null, writer: null });
    expect(state).toMatchObject({
      kind: "not-configured",
      tone: "muted",
      pill: "No bot",
      chip: "Not configured",
    });
  });

  it("says the bot is ok when the gateway is online", () => {
    const state = botState({ configured: true, bot: online, writer: own });
    expect(state).toMatchObject({
      kind: "online",
      tone: "ok",
      pill: "Bot ok",
      chip: "Online",
      detail: online.detail,
    });
  });

  it("says the bot is stopped when the gateway is not running", () => {
    const state = botState({ configured: true, bot: offline, writer: own });
    expect(state).toMatchObject({
      kind: "stopped",
      tone: "danger",
      pill: "Bot offline",
      chip: "Offline",
      detail: offline.detail,
    });
  });

  it("names the other computer that holds the bot lock", () => {
    const state = botState({ configured: true, bot: offline, writer: foreign });
    expect(state).toMatchObject({
      kind: "locked-elsewhere",
      pill: "Bot elsewhere",
      chip: "Another computer",
    });
    expect(state.detail).toContain("Another computer holds the bot lock");
  });

  it("keeps the lock holder above a stale gateway in this app", () => {
    const state = botState({ configured: true, bot: online, writer: foreign });
    expect(state.kind).toBe("locked-elsewhere");
    expect(state.pill).toBe("Bot elsewhere");
  });
});
