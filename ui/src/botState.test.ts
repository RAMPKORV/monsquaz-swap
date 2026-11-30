import { describe, expect, it } from "vitest";
import { botState } from "./botState";
import type { GatewayStatus, WriterStatus } from "./types";

const own: WriterStatus = { state: "own", heartbeatAt: 1_700_000_000, lostLockAt: null };
const foreign: WriterStatus = {
  state: "foreign",
  heartbeatAt: 1_700_000_000,
  lostLockAt: null,
};

function gateway(
  state: GatewayStatus["state"],
  lastError: string | null = null,
): GatewayStatus {
  return {
    state,
    attempt: state === "reconnecting" ? 3 : 0,
    lastError,
    connectedAt: state === "online" ? 1_700_000_000 : null,
    handlerErrors: 0,
  };
}

describe("botState", () => {
  it("says the restore stopped the bot when a token is stored", () => {
    const state = botState({
      configured: true,
      restored: true,
      writer: own,
      gateway: gateway("online"),
    });
    expect(state.kind).toBe("restored");
    expect(state.pill).toBe("Bot stopped");
    expect(state.chip).toBe("Stopped");
    expect(state.detail).toMatch(/restore stopped the bot/i);
    expect(state.detail).toMatch(/Reconnect bot/i);
  });

  it("says no bot token is stored when a restore has no token", () => {
    const state = botState({
      configured: false,
      restored: true,
      writer: own,
      gateway: gateway("online"),
    });
    expect(state.kind).toBe("restored-no-token");
    expect(state.pill).toBe("No bot token");
    expect(state.chip).toBe("No bot token");
    expect(state.detail).toMatch(/no bot token/i);
  });

  it("says the bot is offline when the token is stored but the gateway is down", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: own,
      gateway: gateway("failed", "Discord rejected the bot token"),
    });
    expect(state.kind).toBe("offline");
    expect(state.pill).toBe("Bot offline");
    expect(state.chip).toBe("Offline");
    expect(state.detail).toMatch(/Discord rejected the bot token/);
    expect(state.detail).toMatch(/Reconnect bot/i);
  });

  it("says another computer runs the bot for a foreign lock", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: foreign,
      gateway: gateway("online"),
    });
    expect(state.kind).toBe("locked-elsewhere");
    expect(state.pill).toBe("Bot elsewhere");
    expect(state.chip).toBe("Another computer");
  });

  it("never says Discord is connected when no token is stored", () => {
    const state = botState({
      configured: false,
      restored: false,
      writer: own,
      gateway: gateway("online"),
    });
    expect(state.kind).toBe("not-configured");
    expect(state.detail).not.toMatch(/Connected to Discord/i);
  });
});
