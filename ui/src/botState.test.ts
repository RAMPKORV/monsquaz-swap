import { describe, expect, it } from "vitest";
import { botState, gatewayFromBotHealth } from "./botState";
import type { GatewayStatus, WriterStatus } from "./types";

const own: WriterStatus = { state: "own", heartbeatAt: 1_700_000_000, lostLockAt: null };
const foreign: WriterStatus = {
  state: "foreign",
  heartbeatAt: 1_700_000_000,
  lostLockAt: null,
};

function gateway(state: GatewayStatus["state"], lastError: string | null = null): GatewayStatus {
  return {
    state,
    attempt: state === "reconnecting" ? 3 : 0,
    lastError,
    connectedAt: state === "online" ? 1_700_000_000 : null,
    handlerErrors: 0,
  };
}

/** A shared line never names a control: the surface shows its own control. */
const namesControl = /Check again|Reconnect bot|Open connection settings|Retry/;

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
    expect(state.detail).toMatch(/Start it again/i);
    expect(state.detail).not.toMatch(namesControl);
  });

  it("says no bot token is stored when a restore has no token", () => {
    const state = botState({
      configured: false,
      restored: true,
      writer: own,
      gateway: gateway("online"),
    });
    expect(state.kind).toBe("restored-no-token");
    expect(state.pill).toBe("No bot key");
    expect(state.chip).toBe("No bot key");
    expect(state.detail).toMatch(/no bot key/i);
  });

  // scenario: A bot outage is visible
  it("says the bot reconnects and that offers wait while the gateway is down", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: own,
      gateway: gateway("reconnecting", "Discord closed the connection"),
    });
    expect(state.kind).toBe("reconnecting");
    expect(state.pill).toBe("Bot reconnecting");
    expect(state.detail).toContain("Reconnecting, attempt 3.");
    expect(state.detail).toContain("Offers and replies wait until the bot is back.");
    expect(state.detail).toContain("Discord closed the connection");
  });

  it("says the bot is offline when the token is stored but the gateway is down", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: own,
      gateway: gateway("failed", "Discord not answering"),
    });
    expect(state.kind).toBe("offline");
    expect(state.pill).toBe("Bot offline");
    expect(state.chip).toBe("Offline");
    expect(state.detail).toMatch(/Discord not answering/);
    expect(state.detail).not.toMatch(namesControl);
  });

  it("says the key was rejected, not that a retry can start the bot", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: own,
      gateway: gateway("failed", "Discord rejected the bot key"),
    });
    expect(state.kind).toBe("rejected-key");
    expect(state.pill).toBe("Bot key rejected");
    expect(state.chip).toBe("Key rejected");
    expect(state.detail).toMatch(/Discord rejected the bot key/i);
    expect(state.detail).toMatch(/cannot start/i);
    expect(state.detail).not.toMatch(namesControl);
  });

  it("keeps the rejected key after a reconnect attempt", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: own,
      gateway: gateway("reconnecting", "Discord rejected the bot token"),
    });
    expect(state.kind).toBe("rejected-key");
    expect(state.detail).not.toMatch(/attempt/i);
  });

  it("keeps the rejected key above a free bot lock", () => {
    const state = botState({
      configured: true,
      restored: false,
      writer: { state: "free", heartbeatAt: null, lostLockAt: null },
      gateway: gateway("failed", "Discord rejected the bot key"),
    });
    expect(state.kind).toBe("rejected-key");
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

describe("gatewayFromBotHealth", () => {
  it("reads the polled bot health as the gateway state", () => {
    expect(
      gatewayFromBotHealth({
        status: "Offline",
        label: "Monsquaz Bot",
        detail: "Discord did not answer.",
        lastSeen: null,
      }),
    ).toMatchObject({ state: "failed", lastError: "Discord did not answer." });
    expect(
      gatewayFromBotHealth({
        status: "Reconnecting",
        label: "Monsquaz Bot",
        detail: "Discord is not answering. Attempt 3.",
        lastSeen: null,
      }),
    ).toMatchObject({ state: "reconnecting", attempt: 3 });
    expect(
      gatewayFromBotHealth({
        status: "Online",
        label: "Monsquaz Bot",
        detail: "Connected to Discord.",
        lastSeen: "just now",
      }),
    ).toMatchObject({ state: "online", lastError: null });
  });
});
