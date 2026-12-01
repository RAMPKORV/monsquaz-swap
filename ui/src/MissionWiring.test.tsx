import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "./App";
import { decideSeedReview, pauseEvent, postJoinMessage, resumeEvent } from "./data/client";

// Every client call stays real, except the four commands this suite wires.
// Each command gets a spy, so a control that does nothing fails the test.
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    pauseEvent: vi.fn(original.pauseEvent),
    resumeEvent: vi.fn(original.resumeEvent),
    decideSeedReview: vi.fn(original.decideSeedReview),
    postJoinMessage: vi.fn(original.postJoinMessage),
  };
});

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn().mockResolvedValue(undefined),
}));

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

async function openMission(search: string) {
  setUrl(search);
  render(<App />);
  await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
}

beforeEach(() => {
  vi.mocked(pauseEvent).mockClear();
  vi.mocked(resumeEvent).mockClear();
  vi.mocked(decideSeedReview).mockClear();
  vi.mocked(postJoinMessage).mockClear();
});

afterEach(() => {
  vi.clearAllMocks();
});

describe("event pause and resume (MSW-113)", () => {
  it("pauses the event from the header and states the consequence", async () => {
    await openMission("?demo=1&static=1&view=mission");
    const pause = screen.getByRole("button", { name: "Pause the event" });
    expect(pause).toHaveAccessibleDescription(
      "No offers, reminders, or expiries run. Each deadline moves later by the length of the pause.",
    );
    fireEvent.click(pause);
    expect(vi.mocked(pauseEvent)).toHaveBeenCalledTimes(1);
    // Let the command land: the preview applies the pause, and a leftover
    // promise must not reach the next test (MSW-277).
    expect(await screen.findByText("Event paused. Deadlines are on hold.")).toBeInTheDocument();
  });

  it("shows the pause banner with its length and resumes the event", async () => {
    await openMission("?demo=1&static=1&view=mission&paused=1");
    // The header offers no pause while the event is paused.
    expect(screen.queryByRole("button", { name: "Pause the event" })).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: /^Paused 2h 15m$/ })).toBeInTheDocument();
    const resume = screen.getByRole("button", { name: "Resume" });
    expect(resume).toHaveAccessibleDescription(/moves each open deadline later by 2h 15m/);
    fireEvent.click(resume);
    expect(vi.mocked(resumeEvent)).toHaveBeenCalledTimes(1);
    // The preview applies the resume; wait for it so it cannot leak.
    expect(await screen.findByText(/^Event resumed\./)).toBeInTheDocument();
  });

  it("says Paused in the phase label", async () => {
    await openMission("?demo=1&static=1&view=mission&paused=1");
    const main = screen.getByRole("navigation", { name: "Main" });
    expect(within(main).getByText("Paused")).toBeInTheDocument();
  });

  it("offers no pause control where the engine cannot pause", async () => {
    await openMission("?demo=1&static=1&view=mission&state=seed-setup");
    expect(screen.queryByRole("button", { name: "Pause the event" })).not.toBeInTheDocument();
  });
});

describe("starter pack review (MSW-124)", () => {
  it("lists each flagged seed and keeps one", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet&packReview=1");
    const card = screen.getByRole("region", {
      name: "2 seeds differ from the starter pack",
    });
    expect(card).toHaveTextContent("Hana, track SP6SB8");
    expect(card).toHaveTextContent("It adds the instrument Fast Tracker.");
    expect(card).toHaveTextContent("Ask for a file that uses only the pack, or keep it.");
    fireEvent.click(within(card).getAllByRole("button", { name: "Keep it" })[0]!);
    expect(vi.mocked(decideSeedReview)).toHaveBeenCalledWith("SP6SB8", true);
  });

  it("asks for a resend and states what the person gets", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet&packReview=1");
    const card = screen.getByRole("region", {
      name: "2 seeds differ from the starter pack",
    });
    const resend = within(card).getAllByRole("button", {
      name: "Ask for a resend",
    })[0]!;
    expect(resend).toHaveAccessibleDescription(/Hana gets a message and sends a new file/);
    fireEvent.click(resend);
    expect(vi.mocked(decideSeedReview)).toHaveBeenCalledWith("SP6SB8", false);
  });

  it("shows no review card when every seed matches the pack", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet");
    expect(screen.queryByText(/differs from the starter pack/)).not.toBeInTheDocument();
  });
});

describe("the What needs you index (MSW-162)", () => {
  it("lists the decisions as rows, most urgent first", async () => {
    await openMission("?demo=1&static=1&view=mission");
    const rows = Array.from(document.querySelectorAll(".queue-row")).map((row) => row.textContent);
    // The rows keep the urgency order: the extension outranks a fill-in.
    expect(rows[0]).toMatch(/Extension/);
    expect(rows.length).toBeGreaterThan(0);
    // The deadline is more urgent than the extension, so it owns the card.
    expect(screen.getByRole("region", { name: /missed the deadline/ })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^Open: / }).length).toBeGreaterThan(0);
  });

  it("says so in one line when nothing is open", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet");
    expect(screen.getByText(/Nothing needs you\./)).toBeInTheDocument();
    expect(document.querySelectorAll(".queue-row")).toHaveLength(0);
  });

  it("lists the next step as the card that opens the next round", async () => {
    await openMission("?demo=1&static=1&view=mission&state=round-ready");
    expect(screen.queryByText(/Nothing needs you/)).not.toBeInTheDocument();
    const next = screen.getByRole("button", { name: "Open Round 4" });
    expect(next).toHaveClass("button--primary");
  });
});

describe("event timeline and the join post (MSW-240)", () => {
  it("shows the phases with their real times", async () => {
    await openMission("?demo=1&static=1&view=mission");
    const line = document.querySelector(".timeline-line");
    expect(line).not.toBeNull();
    expect(line).toHaveTextContent(/Seed round closed/);
    expect(line).toHaveTextContent(/Round 3 (closed|closes)/);
    expect(line).toHaveTextContent(/Reveal about/);
  });

  it("says a paused event holds every time", async () => {
    await openMission("?demo=1&static=1&view=mission&paused=1");
    expect(document.querySelector(".timeline-line")).toHaveTextContent(
      "Paused · every time is on hold until you resume.",
    );
  });

  it("posts the join message next to the copy action", async () => {
    await openMission("?demo=1&static=1&view=mission&state=join-phase");
    const post = screen.getByRole("button", { name: "Post the join message" });
    expect(post).toHaveAccessibleDescription(
      "Sends this text to the announcement channel for you.",
    );
    fireEvent.click(post);
    expect(vi.mocked(postJoinMessage)).toHaveBeenCalledTimes(1);
    const sent = vi.mocked(postJoinMessage).mock.calls[0]![0];
    expect(sent).toContain("Run /swap join in the server.");
    expect(
      await screen.findByText("The message is in the announcement channel."),
    ).toBeInTheDocument();
  });

  it("offers no post when the bot cannot send", async () => {
    await openMission("?demo=1&static=1&view=mission&state=join-offline");
    expect(screen.queryByRole("button", { name: "Post the join message" })).not.toBeInTheDocument();
  });
});

describe("a hole left by a person who left (MSW-259)", () => {
  it("names the round and the person and opens the fill-in flow", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet&leftHole=1");
    const card = screen.getByRole("region", {
      name: "Track SP6SB8 needs someone",
    });
    expect(card).toHaveTextContent(
      "Kwame left. Round 3 has no one for track SP6SB8. Choose another person, or the track goes on unchanged.",
    );
    fireEvent.click(within(card).getByRole("button", { name: "Appoint a fill-in" }));
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    expect(within(dialog).getByText("SP6SB8")).toBeInTheDocument();
    expect(within(dialog).getByText("Round")).toBeInTheDocument();
    expect(within(dialog).getByText("3")).toBeInTheDocument();
  });

  it("adds no card for a hole that an assignment row already carries", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet");
    expect(screen.queryByText(/needs someone/)).not.toBeInTheDocument();
  });
});
