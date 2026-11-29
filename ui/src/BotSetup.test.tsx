import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  BotSetupDialog,
  botPageUrl,
  tokenShapeProblem,
} from "./views/BotSetup";
import {
  loadBotChannels,
  loadBotGuilds,
  loadBotMembers,
  sendBotTestDm,
  validateBotToken,
} from "./data/client";
import type { BotPreview, HostSettings } from "./types";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("./data/client", async (original) => ({
  ...(await original<typeof import("./data/client")>()),
  isDemoMode: () => false,
  loadBotMembers: vi.fn(),
  sendBotTestDm: vi.fn(),
  validateBotToken: vi.fn(),
  loadBotGuilds: vi.fn(),
  loadBotChannels: vi.fn(),
}));

const TOKEN = "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc";

function preview(extra: Partial<BotPreview> = {}): BotPreview {
  return {
    botId: "900",
    identity: "Monsquaz Bot (900)",
    inviteUrl:
      "https://discord.com/oauth2/authorize?client_id=500&scope=bot%20applications.commands&permissions=343597501440",
    applicationId: "500",
    requiresCodeGrant: false,
    membersIntent: true,
    ...extra,
  };
}

function settings(owner: string): HostSettings {
  return {
    botConfigured: true,
    botIdentity: "Monsquaz Bot (900)",
    botOwnerId: owner ? "1" : "",
    botOwnerName: owner,
    tokenStorage: "keychain",
    guildId: "10",
    guildName: "Night Shift",
    announcementChannelId: "11",
    announcementChannelName: "swap-announcements",
    revealChannelId: "12",
    revealChannelName: "swap-reveal",
    hostChannelId: "",
    hostChannelName: "",
    dmFallback: true,
    timezone: "Europe/Stockholm",
    retentionDays: 90,
    theme: "dark",
    notifications: { deadlines: true, botOffline: true, releases: true },
  };
}

function open(owner: string, configured = true) {
  const base = settings(owner);
  render(
    <BotSetupDialog
      settings={
        configured
          ? base
          : {
              ...base,
              botConfigured: false,
              botIdentity: "",
              tokenStorage: "none",
              guildId: "",
              announcementChannelId: "",
              revealChannelId: "",
            }
      }
      lockReason={null}
      onClose={() => undefined}
      onSaved={() => undefined}
    />,
  );
  return screen.getByRole("dialog", { name: "Connect the Discord bot" });
}

describe("BotSetupDialog test message", () => {
  beforeEach(() => {
    vi.mocked(validateBotToken).mockReset().mockResolvedValue(preview());
    vi.mocked(loadBotMembers)
      .mockReset()
      .mockResolvedValue([{ id: "77", name: "Mira" }]);
    vi.mocked(sendBotTestDm)
      .mockReset()
      .mockResolvedValue({ messageId: "m1", recipient: "" });
  });

  // scenario: The host sends the test message to a server member
  it("sends the picked member's id to the send command", async () => {
    const dialog = open("Robin");
    fireEvent.click(
      await within(dialog).findByRole("button", {
        name: "Send to someone else",
      }),
    );
    const picker = await within(dialog).findByRole("combobox", {
      name: "Send a test direct message",
    });
    await within(picker).findByRole("option", { name: "Mira" });
    fireEvent.change(picker, { target: { value: "77" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Send test" }));
    expect(
      await within(dialog).findByText("Test message sent to Mira."),
    ).toBeInTheDocument();
    expect(sendBotTestDm).toHaveBeenCalledWith("77");
    expect(screen.queryByLabelText(/user id/i)).toBeNull();
  });

  it("sends to the bot owner without a recipient", async () => {
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Send test" }));
    await within(dialog).findByText("Test message sent to Robin.");
    expect(sendBotTestDm).toHaveBeenCalledWith(undefined);
  });

  // scenario: The app cannot find the owner of the bot application
  it("asks for someone else when the owner is unknown", async () => {
    const dialog = open("");
    expect(
      await within(dialog).findByText(
        "The app does not know the bot owner. Send the test to someone else in the server.",
      ),
    ).toBeInTheDocument();
    expect(
      await within(dialog).findByRole("combobox", {
        name: "Send a test direct message",
      }),
    ).toBeInTheDocument();
  });

  it("explains the intent instead of a picker when the intent is off", async () => {
    vi.mocked(validateBotToken)
      .mockReset()
      .mockResolvedValue(preview({ membersIntent: false }));
    const dialog = open("Robin");
    await within(dialog).findByText(/Turn on Server Members Intent/);
    expect(
      within(dialog).queryByRole("button", { name: "Send to someone else" }),
    ).toBeNull();
    expect(
      within(dialog).getByRole("button", { name: "Send test" }),
    ).toBeEnabled();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Open the Bot page" }),
    );
    expect(openUrl).toHaveBeenCalledWith(
      "https://discord.com/developers/applications/500/bot",
    );
    expect(loadBotMembers).not.toHaveBeenCalled();
  });
});

describe("BotSetupDialog steps", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(openUrl).mockReset().mockResolvedValue(undefined);
    vi.mocked(validateBotToken).mockReset().mockResolvedValue(preview());
    vi.mocked(loadBotGuilds).mockReset().mockResolvedValue([]);
    vi.mocked(loadBotChannels)
      .mockReset()
      .mockResolvedValue([
        { id: "11", name: "swap-announcements" },
        { id: "12", name: "swap-reveal" },
      ]);
  });

  async function paste(dialog: HTMLElement, value: string) {
    fireEvent.change(within(dialog).getByLabelText("Bot token"), {
      target: { value },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(400);
    });
  }

  it("checks a pasted token without a Validate click", async () => {
    const dialog = open("", false);
    expect(
      within(dialog).queryByRole("button", { name: /validate/i }),
    ).toBeNull();
    await paste(dialog, TOKEN);
    expect(validateBotToken).toHaveBeenCalledWith(TOKEN);
    expect(
      await within(dialog).findByText(
        /Token accepted\. Your bot is Monsquaz Bot/,
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/Waiting for the bot to join a server/),
    ).toBeInTheDocument();
  });

  it("finds the server by itself and picks the only one", async () => {
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Add to server" }),
    );
    expect(openUrl).toHaveBeenCalledWith(
      expect.stringContaining("client_id=500"),
    );
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4100);
    });
    expect(await within(dialog).findByText("Night Shift")).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("combobox", { name: "Server" }),
    ).toBeNull();
    expect(loadBotChannels).toHaveBeenCalledWith(TOKEN, "10");
    expect(
      within(dialog).getByRole("button", { name: "Save connection" }),
    ).toBeEnabled();
  });

  it("names the Client Secret without a call to Discord", async () => {
    const dialog = open("", false);
    await paste(dialog, "kxbsDRU5aQ1x7cR8mZ2pV4tN9wE3yH6b");
    expect(
      await within(dialog).findByText(/This looks like the Client Secret/),
    ).toBeInTheDocument();
    expect(validateBotToken).not.toHaveBeenCalled();
  });

  it("stops at the code grant and links to the Bot page", async () => {
    vi.mocked(validateBotToken).mockResolvedValue(
      preview({ requiresCodeGrant: true }),
    );
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    expect(
      await within(dialog).findByText(/Turn off Requires OAuth2 Code Grant/),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Add to server" }),
    ).toBeNull();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Open the Bot page" }),
    );
    expect(openUrl).toHaveBeenCalledWith(
      "https://discord.com/developers/applications/500/bot",
    );
    vi.mocked(validateBotToken).mockResolvedValue(preview());
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Check again" }),
    );
    expect(
      await within(dialog).findByRole("button", { name: "Add to server" }),
    ).toBeInTheDocument();
  });

  it("changes the server of a saved connection without the token", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    const dialog = open("Robin");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Change server or channels" }),
    );
    expect(
      await within(dialog).findByRole("combobox", { name: "Reveal channel" }),
    ).toBeInTheDocument();
    expect(loadBotGuilds).toHaveBeenCalledWith();
    expect(within(dialog).queryByLabelText("Bot token")).toBeNull();
  });
});

describe("bot setup helpers", () => {
  it("names the value that people copy by mistake", () => {
    expect(tokenShapeProblem(TOKEN)).toBeNull();
    expect(tokenShapeProblem("1184276038192123456")).toMatch(/Application ID/);
    expect(tokenShapeProblem("a".repeat(64))).toMatch(/Public Key/);
    expect(tokenShapeProblem("x".repeat(32))).toMatch(/Client Secret/);
    expect(tokenShapeProblem("abc.def")).toMatch(/not a bot token/);
  });

  it("deep links to the Bot page when the application is known", () => {
    expect(botPageUrl("500")).toBe(
      "https://discord.com/developers/applications/500/bot",
    );
    expect(botPageUrl(undefined)).toBe(
      "https://discord.com/developers/applications",
    );
  });
});
