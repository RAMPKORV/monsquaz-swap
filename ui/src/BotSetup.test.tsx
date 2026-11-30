import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { BotSetupDialog } from "./views/BotSetup";
import {
  loadBotChannels,
  loadBotGuilds,
  loadBotMembers,
  saveBotSetup,
  sendBotTestDm,
  validateBotToken,
} from "./data/client";
import type { HostSettings } from "./types";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("./data/client", async (original) => ({
  ...(await original<typeof import("./data/client")>()),
  isDemoMode: () => false,
  loadBotChannels: vi.fn(),
  loadBotGuilds: vi.fn(),
  loadBotMembers: vi.fn(),
  saveBotSetup: vi.fn(),
  sendBotTestDm: vi.fn(),
  validateBotToken: vi.fn(),
}));

function settings(owner: string): HostSettings {
  return {
    botConfigured: true,
    botIdentity: "Monsquaz Bot (900)",
    botOwnerId: owner ? "1" : "",
    botOwnerName: owner,
    botMembersIntent: true,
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

function noToken(): HostSettings {
  return {
    ...settings(""),
    botConfigured: false,
    botIdentity: "",
    tokenStorage: "none",
    guildId: "",
    guildName: "",
    announcementChannelId: "",
    announcementChannelName: "",
    revealChannelId: "",
    revealChannelName: "",
  };
}

function open(owner: string, withSettings: HostSettings = settings(owner)) {
  render(
    <BotSetupDialog
      settings={withSettings}
      lockReason={null}
      onClose={() => undefined}
      onSaved={() => undefined}
    />,
  );
  return screen.getByRole("dialog", { name: "Connect the Discord bot" });
}

const NEW_TOKEN =
  "dddddddddddddddddddddddd.eeeeee.fffffffffffffffffffffffffff";

describe("BotSetupDialog test message", () => {
  beforeEach(() => {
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
      within(dialog).getByRole("button", { name: "Send to someone else" }),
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

  // TODO(scenario): "The saved bot connection shows no second form" waits for
  // the approved Gherkin in the scratchpad file.
  it("shows the saved connection without the token form", () => {
    const dialog = open("Robin");
    expect(within(dialog).queryByLabelText("Bot token")).toBeNull();
    expect(
      within(dialog).queryByRole("button", { name: "Save connection" }),
    ).toBeNull();
    expect(within(dialog).getByText("#swap-announcements")).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Paste a new token" }),
    );
    expect(within(dialog).getByLabelText("Bot token")).toBeInTheDocument();
  });

  it("sends to the bot owner without a recipient", async () => {
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Send a test message (optional)" }));
    await within(dialog).findByText("Test message sent to Robin.");
    expect(sendBotTestDm).toHaveBeenCalledWith(undefined);
  });

  // scenario: The app cannot find the owner of the bot application
  it("asks for someone else when the owner is unknown", async () => {
    const dialog = open("");
    expect(
      within(dialog).getByText(
        "The app does not know the bot owner. Choose a person in the server.",
      ),
    ).toBeInTheDocument();
    expect(
      await within(dialog).findByRole("combobox", {
        name: "Send a test direct message",
      }),
    ).toBeInTheDocument();
  });

  it("names the missing intent when the member list fails", async () => {
    vi.mocked(loadBotMembers).mockReset().mockRejectedValue(new Error("403"));
    const dialog = open("Robin");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Send to someone else" }),
    );
    expect(
      await within(dialog).findByText(
        /To choose someone else, turn on Server Members Intent in the Discord Developer Portal; the test to Robin still works\./,
      ),
    ).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to Robin" }));
    expect(
      within(dialog).getByRole("button", { name: "Send a test message (optional)" }),
    ).toBeEnabled();
  });
});

describe("BotSetupDialog channel mapping", () => {
  beforeEach(() => {
    vi.mocked(loadBotGuilds)
      .mockReset()
      .mockResolvedValue([{ id: "10", name: "Night Shift" }]);
    vi.mocked(loadBotChannels)
      .mockReset()
      .mockResolvedValue([
        { id: "11", name: "swap-announcements" },
        { id: "12", name: "swap-reveal" },
      ]);
    vi.mocked(saveBotSetup).mockReset().mockResolvedValue(settings("Robin"));
    vi.mocked(validateBotToken).mockReset().mockResolvedValue({
      botId: "900",
      identity: "Monsquaz Bot (900)",
      inviteUrl: "https://discord.com/oauth2/authorize",
    });
  });

  // MSW-226: a stored token serves the channel change.
  it("changes the channels with the stored token and no token field", async () => {
    const dialog = open("Robin");
    expect(within(dialog).queryByLabelText("Bot token")).toBeNull();
    expect(
      within(dialog).queryByText(/paste the bot token again/i),
    ).toBeNull();

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Change server or channels" }),
    );
    expect(
      await within(dialog).findByRole("combobox", {
        name: "Announcement channel",
      }),
    ).toBeInTheDocument();
    expect(loadBotGuilds).toHaveBeenCalledWith("");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save connection" }),
    );
    expect(saveBotSetup).toHaveBeenCalledWith(
      expect.objectContaining({
        token: "",
        guildId: "10",
        announcementChannelId: "11",
        revealChannelId: "12",
      }),
    );
  });

  // MSW-226: the first run names the missing token.
  it("shows the paste path when no token is stored", async () => {
    const dialog = open("", noToken());
    expect(
      within(dialog).getByText(
        "No bot token is stored on this computer. Paste the bot token to connect Discord.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Bot token")).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", {
        name: "Change server or channels",
      }),
    ).toBeNull();
  });

  // MSW-226: the secondary action replaces the token.
  it("replaces the stored token from the secondary action", async () => {
    const dialog = open("Robin");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Paste a new token" }),
    );
    fireEvent.change(within(dialog).getByLabelText("Bot token"), {
      target: { value: NEW_TOKEN },
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Validate token" }),
    );
    expect(
      await within(dialog).findByRole("combobox", { name: "Server" }),
    ).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save connection" }),
    );
    expect(saveBotSetup).toHaveBeenCalledWith(
      expect.objectContaining({ token: NEW_TOKEN }),
    );
  });

  it("does not ask for the token again when a stored-token load fails", async () => {
    vi.mocked(loadBotGuilds)
      .mockReset()
      .mockRejectedValue(new Error("Discord did not answer"));
    const dialog = open("Robin");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Change server or channels" }),
    );
    expect(
      await within(dialog).findByText(
        "Discord did not answer. Check the internet connection and try again.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Bot token")).toBeNull();
    expect(within(dialog).queryByText(/paste the bot token/i)).toBeNull();
  });
});
