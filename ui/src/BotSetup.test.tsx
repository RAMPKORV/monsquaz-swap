import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { BotSetupDialog } from "./views/BotSetup";
import { loadBotMembers, sendBotTestDm } from "./data/client";
import type { HostSettings } from "./types";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("./data/client", async (original) => ({
  ...(await original<typeof import("./data/client")>()),
  isDemoMode: () => false,
  loadBotMembers: vi.fn(),
  sendBotTestDm: vi.fn(),
}));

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

function open(owner: string) {
  render(
    <BotSetupDialog
      settings={settings(owner)}
      lockReason={null}
      onClose={() => undefined}
      onSaved={() => undefined}
    />,
  );
  return screen.getByRole("dialog", { name: "Connect the Discord bot" });
}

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
      within(dialog).getByRole("button", { name: "Change connection" }),
    );
    expect(within(dialog).getByLabelText("Bot token")).toBeInTheDocument();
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
      within(dialog).getByText(
        "The app does not know the bot owner. Send the test to someone else in the server.",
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
      within(dialog).getByRole("button", { name: "Send test" }),
    ).toBeEnabled();
  });
});
