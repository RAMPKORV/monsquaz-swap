import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { BotSetupDialog, describeError } from "./views/BotSetup";
import {
  loadBotChannels,
  loadBotGuilds,
  repairBotAccess,
  saveBotSetup,
  searchBotMembers,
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
  searchBotMembers: vi.fn(),
  repairBotAccess: vi.fn(),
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

const NEW_TOKEN = "dddddddddddddddddddddddd.eeeeee.fffffffffffffffffffffffffff";

describe("saved connection", () => {
  it("confirms before the bot leaves the server", async () => {
    vi.mocked(repairBotAccess).mockResolvedValue(
      "https://discord.com/oauth2/authorize?client_id=900",
    );
    open("Robin", {
      ...settings("Robin"),
      botId: "900",
      botInviteUrl: "https://discord.com/oauth2/authorize?client_id=900",
    });
    fireEvent.click(screen.getByRole("button", { name: "Repair access" }));
    fireEvent.click(screen.getByRole("button", { name: "Make the bot leave" }));
    await waitFor(() => expect(repairBotAccess).toHaveBeenCalledTimes(1));
  });

  it("keeps the invite link after a restart", () => {
    open("Robin", {
      ...settings("Robin"),
      botId: "900",
      botInviteUrl: "https://discord.com/oauth2/authorize?client_id=900",
    });
    expect(screen.getByRole("button", { name: "Invite the bot to a server" })).toBeEnabled();
  });
});

describe("bot access errors", () => {
  // scenario: A bot that lost access names the repair
  it("names the permission and the kick-and-reinvite repair", () => {
    const error = describeError("Discord says the bot lacks access", "mapping");
    expect(error.code).toBe("MSW-BOT-005");
    expect(error.message).toContain("View Channel and Send Messages");
    expect(error.message).toContain("kick the bot and invite it again");
  });
});

describe("BotSetupDialog test message", () => {
  beforeEach(() => {
    vi.mocked(searchBotMembers)
      .mockReset()
      .mockResolvedValue({
        members: [{ id: "77", name: "Mira", username: "mira", bot: false, pending: false }],
        truncated: false,
      });
    vi.mocked(sendBotTestDm).mockReset().mockResolvedValue({ messageId: "m1", recipient: "" });
  });

  // scenario: The host sends the test message to a server member
  it("sends the picked member's id to the send command", async () => {
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to someone else" }));
    const picker = await within(dialog).findByRole("combobox", {
      name: "Send a test direct message",
    });
    fireEvent.change(picker, { target: { value: "Mi" } });
    await within(dialog).findByRole("option", { name: /Mira/ });
    fireEvent.click(within(dialog).getByRole("option", { name: /Mira/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Send test" }));
    expect(await within(dialog).findByText("Test message sent to Mira.")).toBeInTheDocument();
    expect(sendBotTestDm).toHaveBeenCalledWith("77");
    expect(screen.queryByLabelText(/user id/i)).toBeNull();
  });

  // TODO(scenario): "The saved bot connection shows no second form" waits for
  // the approved Gherkin in the scratchpad file.
  it("shows the saved connection without the token form", () => {
    const dialog = open("Robin");
    expect(within(dialog).queryByLabelText("Bot key (a long password you copy)")).toBeNull();
    expect(within(dialog).queryByRole("button", { name: "Save connection" })).toBeNull();
    expect(within(dialog).getByText("#swap-announcements")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Paste a new key" }));
    expect(within(dialog).getByLabelText("Bot key (a long password you copy)")).toBeInTheDocument();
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
      await within(dialog).findByRole("combobox", {
        name: "Send a test direct message",
      }),
    ).toBeInTheDocument();
  });
  it("shows a search failure without hiding the owner default", async () => {
    vi.mocked(searchBotMembers).mockReset().mockRejectedValue(new Error("403"));
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to someone else" }));
    const picker = within(dialog).getByRole("combobox", {
      name: "Send a test direct message",
    });
    fireEvent.change(picker, { target: { value: "Mi" } });
    expect(await within(dialog).findByText("403")).toBeInTheDocument();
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
  // scenario: The host changes the server and channels with the stored token

  // MSW-226: a stored token serves the channel change.
  it("changes the channels with the stored token and no token field", async () => {
    const dialog = open("Robin");
    expect(within(dialog).queryByLabelText("Bot key (a long password you copy)")).toBeNull();
    expect(within(dialog).queryByText(/paste the bot key again/i)).toBeNull();

    fireEvent.click(within(dialog).getByRole("button", { name: "Change server or channels" }));
    expect(
      await within(dialog).findByRole("combobox", {
        name: "Announcement channel",
      }),
    ).toBeInTheDocument();
    expect(loadBotGuilds).toHaveBeenCalledWith("");
    fireEvent.click(within(dialog).getByRole("button", { name: "Save connection" }));
    expect(saveBotSetup).toHaveBeenCalledWith(
      expect.objectContaining({
        token: "",
        guildId: "10",
        announcementChannelId: "11",
        revealChannelId: "12",
      }),
    );
  });
  // scenario: No bot token is stored on this computer

  // MSW-226: the first run names the missing token.
  it("shows the paste path when no token is stored", async () => {
    const dialog = open("", noToken());
    expect(
      within(dialog).getByText(
        "No bot key is stored on this computer. Paste the bot key to connect Discord.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Bot key (a long password you copy)")).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", {
        name: "Change server or channels",
      }),
    ).toBeNull();
  });

  it("opens the bot key help on the paste path", () => {
    const dialog = open("", noToken());
    const guide = within(dialog).getByText("How to create a bot key").closest("details");
    expect(guide).not.toBeNull();
    expect((guide as HTMLDetailsElement).open).toBe(true);
    // Three steps: create, name, and copy the key. The bot reads DMs, so
    // Message Content Intent is not needed (MSW-257).
    expect(guide!.querySelectorAll("li")).toHaveLength(3);
    expect(guide!.textContent).not.toContain("Message Content Intent");
    expect(
      within(dialog).getByText(
        "Discord calls this a token. Like a key to your group. Only you see it.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Never share this key with anyone.")).toBeInTheDocument();
  });
  // scenario: The app names a pasted client secret
  it("tells the host to copy the bot key when Discord rejects a client secret", async () => {
    vi.mocked(validateBotToken)
      .mockReset()
      .mockRejectedValue(new Error("the bot token does not have the expected three-part shape"));
    const dialog = open("", noToken());
    fireEvent.change(within(dialog).getByLabelText("Bot key (a long password you copy)"), {
      target: { value: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Check key" }));
    expect(
      await within(dialog).findByText(
        "Discord rejected this key. Copy it again from the Bot tab in the Discord Developer Portal. Do not use the client secret.",
      ),
    ).toBeInTheDocument();
    expect(saveBotSetup).not.toHaveBeenCalled();
  });

  // scenario: The host replaces the stored bot token

  // MSW-226: the secondary action replaces the token.
  it("replaces the stored token from the secondary action", async () => {
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(within(dialog).getByLabelText("Bot key (a long password you copy)"), {
      target: { value: NEW_TOKEN },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Check key" }));
    expect(await within(dialog).findByRole("combobox", { name: "Server" })).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Save connection" }));
    expect(saveBotSetup).toHaveBeenCalledWith(expect.objectContaining({ token: NEW_TOKEN }));
  });
  // scenario: A failed channel request does not ask for the stored token

  it("does not ask for the token again when a stored-token load fails", async () => {
    vi.mocked(loadBotGuilds).mockReset().mockRejectedValue(new Error("Discord did not answer"));
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Change server or channels" }));
    expect(
      await within(dialog).findByText(
        "Discord did not answer. Check the internet connection and try again.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Bot key (a long password you copy)")).toBeNull();
    expect(within(dialog).queryByText(/paste the bot key/i)).toBeNull();
  });
});

const TOKEN = "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc";
const ONE_SERVER = [{ id: "900", name: "The Night Shift" }];
const JOIN_CHANNELS = [
  { id: "9001", name: "swap-announcements" },
  { id: "9002", name: "swap-reveal" },
];

async function advance(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

async function openWaiting() {
  const onClose = vi.fn();
  const onSaved = vi.fn();
  const view = render(
    <BotSetupDialog settings={noToken()} lockReason={null} onClose={onClose} onSaved={onSaved} />,
  );
  fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
    target: { value: TOKEN },
  });
  fireEvent.click(screen.getByRole("button", { name: "Check key" }));
  await screen.findByRole("heading", { name: "Waiting for the bot to join" });
  return { ...view, onClose, onSaved };
}

describe("bot join detection", () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    window.history.pushState({}, "", "/");
    vi.mocked(validateBotToken).mockReset().mockResolvedValue({
      botId: "900",
      identity: "Monsquaz Bot (900)",
      inviteUrl: "https://discord.com/oauth2/authorize",
    });
    vi.mocked(loadBotChannels).mockReset().mockResolvedValue(JOIN_CHANNELS);
    vi.mocked(loadBotGuilds).mockReset();
    vi.mocked(saveBotSetup).mockReset();
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: vi.fn().mockResolvedValue(undefined) },
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });
  // scenario: The app finds the server after the invite

  // TODO(MSW-189): map after the Gherkin is approved: The app finds the server after the host adds the bot.
  it("discovers a server by itself and selects the only one", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValueOnce([]).mockResolvedValue(ONE_SERVER);
    await openWaiting();

    expect(loadBotGuilds).toHaveBeenCalledTimes(1);
    await advance(4_000);

    expect(await screen.findByText("Bot joined The Night Shift.")).toBeInTheDocument();
    expect(screen.getByLabelText("Server")).toHaveValue("900");
    expect(screen.getByLabelText("Announcement channel")).toHaveValue("9001");
    expect(screen.getByRole("button", { name: "Save connection" })).toBeEnabled();
  });

  it("stops polling when the dialog closes", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([]);
    const { unmount } = await openWaiting();
    expect(loadBotGuilds).toHaveBeenCalledTimes(1);

    unmount();
    await advance(8_000);

    expect(loadBotGuilds).toHaveBeenCalledTimes(1);
  });

  // TODO(MSW-190): map after the Gherkin is approved: Discord refuses a check while the app waits for the bot.
  it("backs off after Discord refuses a check and says so", async () => {
    vi.mocked(loadBotGuilds)
      .mockResolvedValueOnce([])
      .mockRejectedValueOnce(new Error("Discord rate-limited the request"))
      .mockResolvedValue([]);
    await openWaiting();

    await advance(4_000);
    expect(await screen.findByText("Discord is busy. The app tries again.")).toBeInTheDocument();
    expect(loadBotGuilds).toHaveBeenCalledTimes(2);

    // The next check waits twice as long: not at 4 s, yes at 8 s.
    await advance(4_000);
    expect(loadBotGuilds).toHaveBeenCalledTimes(2);
    await advance(4_000);
    expect(loadBotGuilds).toHaveBeenCalledTimes(3);
  });

  it("keeps Save and the channel pickers out of reach while waiting", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([]);
    await openWaiting();

    expect(screen.queryByLabelText("Server")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Announcement channel")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Reveal channel")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Invite the bot to a server" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Copy invite link" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Check now" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeEnabled();
  });

  it("puts the keychain action inside its notice", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue(ONE_SERVER);
    vi.mocked(saveBotSetup).mockRejectedValue(new Error("The OS keychain is not available."));
    render(
      <BotSetupDialog settings={noToken()} lockReason={null} onClose={vi.fn()} onSaved={vi.fn()} />,
    );
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));

    const notice = (await screen.findByText(/does not provide a keychain/i)).closest(".warning");
    expect(notice).not.toBeNull();
    expect(
      within(notice as HTMLElement).queryByText(/select use this session/i),
    ).not.toBeInTheDocument();
    fireEvent.click(
      within(notice as HTMLElement).getByRole("checkbox", {
        name: /use this session only/i,
      }),
    );
    expect(screen.getByRole("button", { name: "Save for this session" })).toBeEnabled();
  });

  it("keeps the remove action in the footer, outside the scrolling body", async () => {
    open("Robin");
    const remove = screen.getByRole("button", { name: "Remove connection" });
    expect(remove.closest(".dialog__footer")).not.toBeNull();
    expect(remove.closest(".dialog__body")).toBeNull();
    expect(
      document.getElementById(remove.getAttribute("aria-describedby") ?? ""),
    ).toHaveTextContent(/Deletes the stored key and the channel choices/i);
    fireEvent.click(remove);
    expect(
      await screen.findByRole("alertdialog", {
        name: "Remove the bot connection?",
      }),
    ).toBeInTheDocument();
  });

  it("scrolls and focuses the remove question and hides the footer trigger", async () => {
    const scroll = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scroll;
    try {
      open("Robin");
      fireEvent.click(screen.getByRole("button", { name: "Remove connection" }));

      const question = await screen.findByRole("heading", {
        name: "Remove the bot connection?",
      });
      await waitFor(() => expect(question).toHaveFocus());
      expect(scroll).toHaveBeenCalled();
      expect(screen.queryByRole("button", { name: "Remove connection" })).toBeNull();
      expect(screen.getByRole("button", { name: "Confirm remove connection" })).toBeInTheDocument();
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  // TODO(scenario): map "A new server arrives while the host edits the channel picks" after approval.
  it("keeps unsaved channel picks on the same server after a refresh", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([{ id: "900", name: "The Night Shift" }]);
    vi.mocked(validateBotToken).mockResolvedValue({
      botId: "900",
      identity: "Monsquaz Bot (900)",
      inviteUrl: "https://discord.com/oauth2/authorize",
    });
    vi.mocked(loadBotChannels).mockResolvedValue([
      { id: "9001", name: "swap-announcements" },
      { id: "9002", name: "swap-reveal" },
      { id: "9003", name: "swap-host" },
    ]);
    render(
      <BotSetupDialog settings={noToken()} lockReason={null} onClose={vi.fn()} onSaved={vi.fn()} />,
    );
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByRole("combobox", { name: "Announcement channel" });

    fireEvent.change(screen.getByLabelText("Announcement channel"), {
      target: { value: "9003" },
    });
    fireEvent.change(screen.getByLabelText("Reveal channel"), {
      target: { value: "9001" },
    });
    fireEvent.change(screen.getByLabelText("Host channel"), {
      target: { value: "9002" },
    });

    fireEvent.click(screen.getByRole("button", { name: "Check for new servers" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Save connection" })).toBeEnabled(),
    );

    expect(screen.getByLabelText("Announcement channel")).toHaveValue("9003");
    expect(screen.getByLabelText("Reveal channel")).toHaveValue("9001");
    expect(screen.getByLabelText("Host channel")).toHaveValue("9002");
  });

  it("cancels the remove confirmation before it closes the bot dialog", async () => {
    const dialog = open("Robin");
    fireEvent.click(within(dialog).getByRole("button", { name: "Remove connection" }));
    await within(dialog).findByRole("alertdialog", { name: "Remove the bot connection?" });
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() =>
      expect(
        within(dialog).queryByRole("alertdialog", { name: "Remove the bot connection?" }),
      ).toBeNull(),
    );
    // The dialog and the saved connection are still there.
    expect(within(dialog).getByText("#swap-announcements")).toBeInTheDocument();
  });

  it("opens the token field when the restore check sends the host for a new token", async () => {
    render(
      <BotSetupDialog
        settings={settings("Robin")}
        lockReason={null}
        replaceTokenOnOpen
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const token = await screen.findByLabelText("Bot key (a long password you copy)");
    await waitFor(() => expect(token).toHaveFocus());
    expect(
      screen.getByText(/Enter the key for the bot account that was connected/i),
    ).toBeInTheDocument();
    expect(screen.queryByText(/You do not need to paste it again/i)).not.toBeInTheDocument();
  });

  it("puts the channel refresh action inside its notice", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue(ONE_SERVER);
    vi.mocked(loadBotChannels).mockResolvedValue([]);
    render(
      <BotSetupDialog settings={noToken()} lockReason={null} onClose={vi.fn()} onSaved={vi.fn()} />,
    );
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));

    const notice = (await screen.findByText(/no text channels/i)).closest(".bot-notice");
    expect(notice).not.toBeNull();
    expect(
      within(notice as HTMLElement).getByRole("button", {
        name: "Check for new servers",
      }),
    ).toBeInTheDocument();
  });

  it("keeps the previous connection when the host cancels", async () => {
    vi.mocked(loadBotGuilds).mockResolvedValue([]);
    vi.mocked(saveBotSetup).mockResolvedValue(settings("Robin"));
    const previous = settings("Robin");

    function Harness() {
      const [isOpen, setOpen] = useState(true);
      const [current, setCurrent] = useState(previous);
      return (
        <>
          <button type="button" onClick={() => setOpen(true)}>
            Open setup
          </button>
          {isOpen ? (
            <BotSetupDialog
              settings={current}
              lockReason={null}
              onClose={() => setOpen(false)}
              onSaved={setCurrent}
            />
          ) : null}
        </>
      );
    }

    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByRole("heading", { name: "Waiting for the bot to join" });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(saveBotSetup).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Open setup" }));
    expect(await screen.findByText("Night Shift")).toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: "Waiting for the bot to join" }),
    ).not.toBeInTheDocument();
  });
});
