import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  BotSetupDialog,
  botPageUrl,
  tokenShapeProblem,
  tokenStoreName,
} from "./views/BotSetup";
import {
  loadBotChannels,
  loadBotGuilds,
  loadBotMembers,
  saveBotSetup,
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
  saveBotSetup: vi.fn(),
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

function open(
  owner: string,
  configured = true,
  onSetUpEvent: () => void = () => undefined,
) {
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
      onSetUpEvent={onSetUpEvent}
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
    fireEvent.click(
      within(dialog).getByRole("button", {
        name: "Send a test message (optional)",
      }),
    );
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

  // scenario: The test message goes to the bot owner without the intent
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
      within(dialog).getByRole("button", {
        name: "Send a test message (optional)",
      }),
    ).toBeEnabled();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Open the Bot page" }),
    );
    expect(openUrl).toHaveBeenCalledWith(
      "https://discord.com/developers/applications/500/bot",
    );
    expect(loadBotMembers).not.toHaveBeenCalled();
    expect(within(dialog).queryByRole("combobox")).toBeNull();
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

  function pickChannels(dialog: HTMLElement) {
    fireEvent.change(within(dialog).getByLabelText("Announcement channel"), {
      target: { value: "11" },
    });
    fireEvent.change(within(dialog).getByLabelText("Reveal channel"), {
      target: { value: "12" },
    });
  }

  async function paste(dialog: HTMLElement, value: string) {
    fireEvent.change(within(dialog).getByLabelText("Bot token"), {
      target: { value },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(400);
    });
  }

  // scenario: The app checks a pasted token straight away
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

  // scenario: The app finds the server without a refresh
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
    // PICK: the app does not choose the channels for the host.
    expect(
      within(dialog).getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
    expect(
      within(dialog).getByText(
        "The bot is in Night Shift. Choose two channels, then select Save connection.",
      ),
    ).toBeInTheDocument();
    pickChannels(dialog);
    expect(
      within(dialog).getByRole("button", { name: "Save connection" }),
    ).toBeEnabled();
  });

  // scenario: The app stops and slows the server search
  it("slows the server search when Discord is busy and stops after a server", async () => {
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Waiting for the bot to join a server/);
    expect(loadBotGuilds).toHaveBeenCalledTimes(1);
    vi.mocked(loadBotGuilds).mockRejectedValueOnce(
      new Error("Discord rate-limited the request"),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4100);
    });
    expect(loadBotGuilds).toHaveBeenCalledTimes(2);
    expect(
      within(dialog).getByText("Discord is busy. The app tries again."),
    ).toBeInTheDocument();
    // The next search waits twice as long.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4100);
    });
    expect(loadBotGuilds).toHaveBeenCalledTimes(2);
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4100);
    });
    expect(loadBotGuilds).toHaveBeenCalledTimes(3);
    expect(await within(dialog).findByText("Night Shift")).toBeInTheDocument();
    expect(
      within(dialog).queryByText("Discord is busy. The app tries again."),
    ).toBeNull();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30000);
    });
    expect(loadBotGuilds).toHaveBeenCalledTimes(3);
  });

  it("names Manage Server up front and under Add to server", async () => {
    const dialog = open("", false);
    expect(
      within(dialog).getByText(/you need Manage Server on your Discord server/),
    ).toBeInTheDocument();
    expect(document.activeElement).toBe(
      within(dialog).getByRole("button", { name: "Open the Developer Portal" }),
    );
    await paste(dialog, TOKEN);
    const hint = await within(dialog).findByText(
      "Your server is not in Discord's list? You need Manage Server. Select Copy link and send the link to an admin.",
    );
    const waiting = within(dialog).getByText(
      /Waiting for the bot to join a server/,
    );
    expect(
      hint.compareDocumentPosition(waiting) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("copies a permission error for an admin", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    const refusal =
      "The bot cannot post in #swap-reveal. Select the gear (Edit Channel) next to #swap-reveal → Permissions. Add Monsquaz Bot (Add members or roles, or + under Advanced permissions). Allow View Channel and Send Messages.";
    vi.mocked(saveBotSetup).mockReset().mockRejectedValue(refusal);
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Choose two channels/);
    pickChannels(dialog);
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save connection" }),
    );
    expect(
      await within(dialog).findByText(
        "No permission to change the channel? Send this message to an admin.",
      ),
    ).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Copy message" }),
    );
    expect(writeText).toHaveBeenCalledWith(refusal);
  });

  // scenario: The app names a value that is not the bot token
  it("names the Client Secret without a call to Discord", async () => {
    const dialog = open("", false);
    await paste(dialog, "kxbsDRU5aQ1x7cR8mZ2pV4tN9wE3yH6b");
    expect(
      await within(dialog).findByText(
        "This looks like the Client Secret. Copy the token from the Bot page, under Token.",
      ),
    ).toBeInTheDocument();
    expect(validateBotToken).not.toHaveBeenCalled();
    expect(loadBotGuilds).not.toHaveBeenCalled();
  });

  // scenario: The code grant setting stops the invite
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
    expect(
      within(dialog).queryByRole("textbox", { name: "Bot invite link" }),
    ).toBeNull();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Open the Bot page" }),
    );
    expect(openUrl).toHaveBeenCalledWith(
      "https://discord.com/developers/applications/500/bot",
    );
    vi.mocked(validateBotToken).mockResolvedValue(preview());
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Check the Bot page again" }),
    );
    expect(
      await within(dialog).findByRole("button", { name: "Add to server" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("textbox", { name: "Bot invite link" }),
    ).toHaveValue(preview().inviteUrl);
  });

  it("says where the token goes before the host pastes it", () => {
    const dialog = open("", false);
    expect(
      within(dialog).getByText(/The app sends the token only to Discord\./),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /Leave the switches on the Bot page as they are\./,
      ),
    ).toBeInTheDocument();
  });

  // scenario: The host can copy the invite link for a server manager
  it("shows the invite link with Copy before the browser fails", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    const link = await within(dialog).findByRole("textbox", {
      name: "Bot invite link",
    });
    expect(link).toHaveValue(preview().inviteUrl);
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy link" }));
    expect(writeText).toHaveBeenCalledWith(preview().inviteUrl);
    expect(await within(dialog).findByText("Link copied.")).toBeInTheDocument();
  });

  // scenario: The host can copy the invite link for a server manager
  it("offers the admin route after one minute of waiting", async () => {
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Waiting for the bot to join a server/);
    expect(within(dialog).queryByText(/Still waiting\?/)).toBeNull();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(61000);
    });
    expect(within(dialog).getByText(/Still waiting\?/)).toBeInTheDocument();
  });

  // scenario: The app warns about a private channel before the save
  it("warns about a private channel before the save", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    vi.mocked(loadBotChannels).mockResolvedValue([
      { id: "11", name: "swap-announcements", private: false },
      { id: "12", name: "swap-reveal", private: true },
    ]);
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Choose two channels/);
    pickChannels(dialog);
    expect(
      await within(dialog).findByText(
        /#swap-reveal is private\. Before you save, select the gear \(Edit Channel\) next to #swap-reveal → Permissions\. Add Monsquaz Bot/,
      ),
    ).toBeInTheDocument();
  });

  // scenario: The host tries the save again after a permission fix
  it("retries a refused save with Check again", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    vi.mocked(saveBotSetup)
      .mockReset()
      .mockRejectedValueOnce(
        "The bot cannot post in #swap-reveal. Select the gear (Edit Channel) next to #swap-reveal → Permissions. Add Monsquaz Bot (Add members or roles, or + under Advanced permissions). Allow View Channel and Send Messages.",
      )
      .mockResolvedValueOnce({ ...settings("Robin") });
    const dialog = open("", false);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Choose two channels/);
    pickChannels(dialog);
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save connection" }),
    );
    expect(
      await within(dialog).findByText(
        /^The bot cannot post in #swap-reveal\..*Allow View Channel and Send Messages\./,
      ),
    ).toBeInTheDocument();
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Check again" }),
    );
    expect(
      await within(dialog).findByText(
        /Connection saved\. The bot is online but posts nothing until you open an event\./,
      ),
    ).toBeInTheDocument();
    expect(saveBotSetup).toHaveBeenCalledTimes(2);
  });

  // scenario: The saved connection leads to the event setup
  it("leads to the event setup after the save", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([
      { id: "10", name: "Night Shift" },
    ]);
    vi.mocked(saveBotSetup)
      .mockReset()
      .mockResolvedValue({ ...settings("Robin") });
    const onSetUpEvent = vi.fn();
    const dialog = open("", false, onSetUpEvent);
    await paste(dialog, TOKEN);
    await within(dialog).findByText(/Choose two channels/);
    pickChannels(dialog);
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save connection" }),
    );
    const next = await within(dialog).findByRole("button", {
      name: "Set up the event",
    });
    await waitFor(() => expect(document.activeElement).toBe(next));
    fireEvent.click(next);
    expect(onSetUpEvent).toHaveBeenCalled();
    expect(
      within(dialog).getByText(
        "The test goes to you (Robin), because you made the bot.",
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", {
        name: "Send a test message (optional)",
      }),
    ).toBeInTheDocument();
  });

  // scenario: The host changes the server or channels without the token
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
  // scenario: The app names a value that is not the bot token
  it("names the value that people copy by mistake", () => {
    expect(tokenShapeProblem(TOKEN)).toBeNull();
    const where = "Copy the token from the Bot page, under Token.";
    expect(tokenShapeProblem("1184276038192123456")).toBe(
      `This is the Application ID, not the token. ${where}`,
    );
    expect(tokenShapeProblem("a".repeat(64))).toBe(
      `This is the Public Key, not the token. ${where}`,
    );
    expect(tokenShapeProblem("x".repeat(32))).toBe(
      `This looks like the Client Secret. ${where}`,
    );
    expect(tokenShapeProblem("abc.def")).toMatch(/not a bot token/);
  });

  it("names the password store of each system", () => {
    expect(tokenStoreName("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe(
      "Windows Credential Manager",
    );
    expect(tokenStoreName("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe(
      "the macOS Keychain",
    );
    expect(tokenStoreName("Mozilla/5.0 (X11; Linux x86_64)")).toBe(
      "the Linux Secret Service",
    );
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
