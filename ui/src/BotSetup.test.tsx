import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { BotSetupDialog } from "./views/BotSetup";
import type { HostSettings } from "./types";

// The fake port: every Discord call is a controlled promise.
const port = vi.hoisted(() => ({
  validate: vi.fn(),
  guilds: vi.fn(),
  channels: vi.fn(),
  save: vi.fn(),
}));

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    validateBotToken: port.validate,
    loadBotGuilds: port.guilds,
    loadBotChannels: port.channels,
    saveBotSetup: port.save,
  };
});

const TOKEN = "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc";
const PREVIEW = {
  botId: "1184276038192",
  identity: "Monsquaz Bot (1184276038192)",
  inviteUrl:
    "https://discord.com/oauth2/authorize?client_id=1184276038192&scope=bot%20applications.commands&permissions=117760",
};
const ONE_SERVER = [{ id: "1184276038192", name: "The Night Shift" }];
const CHANNELS = [
  { id: "1184276040001", name: "swap-announcements" },
  { id: "1184276040002", name: "swap-reveal" },
];

function settings(overrides: Partial<HostSettings> = {}): HostSettings {
  return {
    botConfigured: false,
    botIdentity: "",
    tokenStorage: "none",
    guildId: "",
    guildName: "",
    announcementChannelId: "",
    announcementChannelName: "",
    revealChannelId: "",
    revealChannelName: "",
    hostChannelId: "",
    hostChannelName: "",
    dmFallback: false,
    timezone: "UTC",
    retentionDays: 30,
    theme: "dark",
    notifications: { deadlines: true, botOffline: true, releases: true },
    ...overrides,
  };
}

async function advance(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

async function openWaiting() {
  const onClose = vi.fn();
  const onSaved = vi.fn();
  const view = render(
    <BotSetupDialog
      settings={settings()}
      lockReason={null}
      onClose={onClose}
      onSaved={onSaved}
    />,
  );
  fireEvent.change(screen.getByLabelText("Bot token"), {
    target: { value: TOKEN },
  });
  fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
  await screen.findByRole("heading", { name: "Waiting for the bot to join" });
  return { ...view, onClose, onSaved };
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  window.history.pushState({}, "", "/");
  port.validate.mockResolvedValue(PREVIEW);
  port.channels.mockResolvedValue(CHANNELS);
  port.guilds.mockReset();
  port.save.mockReset();
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: vi.fn().mockResolvedValue(undefined) },
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("bot join detection", () => {
  it("discovers a server by itself and selects the only one", async () => {
    port.guilds.mockResolvedValueOnce([]).mockResolvedValue(ONE_SERVER);
    await openWaiting();

    expect(port.guilds).toHaveBeenCalledTimes(1);
    await advance(4_000);

    expect(await screen.findByText("Bot joined The Night Shift.")).toBeInTheDocument();
    expect(screen.getByLabelText("Server")).toHaveValue("1184276038192");
    expect(screen.getByLabelText("Announcement channel")).toHaveValue(
      "1184276040001",
    );
    expect(screen.getByRole("button", { name: "Save connection" })).toBeEnabled();
  });

  it("stops polling when the dialog closes", async () => {
    port.guilds.mockResolvedValue([]);
    const { unmount } = await openWaiting();
    expect(port.guilds).toHaveBeenCalledTimes(1);

    unmount();
    await advance(8_000);

    expect(port.guilds).toHaveBeenCalledTimes(1);
  });

  it("backs off after Discord refuses a check and says so", async () => {
    port.guilds
      .mockResolvedValueOnce([])
      .mockRejectedValueOnce(new Error("Discord rate-limited the request"))
      .mockResolvedValue([]);
    await openWaiting();

    await advance(4_000);
    expect(
      await screen.findByText("Discord is busy. The app tries again."),
    ).toBeInTheDocument();
    expect(port.guilds).toHaveBeenCalledTimes(2);

    // The next check waits twice as long: not at 4 s, yes at 8 s.
    await advance(4_000);
    expect(port.guilds).toHaveBeenCalledTimes(2);
    await advance(4_000);
    expect(port.guilds).toHaveBeenCalledTimes(3);
  });

  it("keeps Save and the channel pickers out of reach while waiting", async () => {
    port.guilds.mockResolvedValue([]);
    await openWaiting();

    expect(screen.queryByLabelText("Server")).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText("Announcement channel"),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Reveal channel")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Send a test direct message")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "Open invite" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Copy invite link" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Check now" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeEnabled();
  });

  it("puts the keychain action inside its notice", async () => {
    port.guilds.mockResolvedValue(ONE_SERVER);
    port.save.mockRejectedValue(
      new Error("The OS keychain is not available."),
    );
    render(
      <BotSetupDialog
        settings={settings()}
        lockReason={null}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));

    const notice = (
      await screen.findByText(/does not provide a keychain/i)
    ).closest(".warning");
    expect(notice).not.toBeNull();
    expect(
      within(notice as HTMLElement).queryByText(/select use this session/i),
    ).not.toBeInTheDocument();
    fireEvent.click(
      within(notice as HTMLElement).getByRole("checkbox", {
        name: /use this session only/i,
      }),
    );
    expect(
      screen.getByRole("button", { name: "Save for this session" }),
    ).toBeEnabled();
  });

  it("puts the channel refresh action inside its notice", async () => {
    port.guilds.mockResolvedValue(ONE_SERVER);
    port.channels.mockResolvedValue([{ id: "c1", name: "swap-chat" }]);
    render(
      <BotSetupDialog
        settings={settings()}
        lockReason={null}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));

    const notice = (await screen.findByText(/one text channel/i)).closest(
      ".bot-notice",
    );
    expect(notice).not.toBeNull();
    expect(
      within(notice as HTMLElement).getByRole("button", {
        name: "Refresh servers",
      }),
    ).toBeInTheDocument();
  });

  it("keeps the previous connection when the host cancels", async () => {
    port.guilds.mockResolvedValue([]);
    port.save.mockResolvedValue(settings());
    const previous = settings({
      botConfigured: true,
      botIdentity: PREVIEW.identity,
      tokenStorage: "keychain",
      guildId: "old-guild",
      guildName: "Old Server",
      announcementChannelId: "old-announcement",
      announcementChannelName: "old-announcements",
      revealChannelId: "old-reveal",
      revealChannelName: "old-reveal",
    });

    function Harness() {
      const [open, setOpen] = useState(true);
      const [current, setCurrent] = useState(previous);
      return (
        <>
          <button type="button" onClick={() => setOpen(true)}>
            Open setup
          </button>
          {open ? (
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
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: { value: TOKEN },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByRole("heading", { name: "Waiting for the bot to join" });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(port.save).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Open setup" }));
    expect(await screen.findByText("Old Server")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Waiting for the bot to join" })).not.toBeInTheDocument();
  });
});
