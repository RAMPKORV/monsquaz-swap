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
      "No offers, reminders, expiries, or fill-in appointments run. Each deadline moves later by the length of the pause.",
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
    // One row per person, and no track code (D-113, R1 #15).
    expect(card).toHaveTextContent("Hana · It adds the instrument Fast Tracker.");
    expect(card).not.toHaveTextContent("SP6SB8");
    expect(card).toHaveTextContent("Ask for a file that uses only the pack, or keep it.");
    expect(card.textContent?.match(/Keep: the seed stays as it is\./g)).toHaveLength(1);
    fireEvent.click(within(card).getAllByRole("button", { name: "Keep" })[0]!);
    expect(vi.mocked(decideSeedReview)).toHaveBeenCalledWith("SP6SB8", true);
  });

  // scenario: The pack review ask is disabled after the start and names a real control
  it("disables the resend ask after the start and names a control that exists", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet&packReview=1");
    const card = screen.getByRole("region", {
      name: "2 seeds differ from the starter pack",
    });
    const resend = within(card).getAllByRole("button", {
      name: "Ask for a new file",
    })[0]!;
    expect(resend).toBeDisabled();
    // The schedule has started, so round one cannot reopen from this screen.
    expect(card).toHaveTextContent(
      "The schedule has started. Keep the seed, or remove them from the swap.",
    );
  });

  it("asks for a resend before Round 1 closes and states what the person gets", async () => {
    await openMission("?demo=1&static=1&view=mission&state=join-phase&packReview=1");
    const card = screen.getByRole("region", {
      name: "2 seeds differ from the starter pack",
    });
    const resend = within(card).getAllByRole("button", {
      name: "Ask for a new file",
    })[0]!;
    expect(resend).toHaveAccessibleDescription(/^Hana · /);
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
    expect(
      screen.getAllByRole("button", { name: /^(Open|Needs your decision): / }).length,
    ).toBeGreaterThan(0);
  });

  it("says so in one line when nothing is open", async () => {
    // The dense demo is an open round with no decision.
    setUrl("?demo=1&static=1&view=mission&state=dense");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Winter Tracker Marathon" });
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
    // D-128: the seed round is closed, so its deadline is not on the card.
    expect(line).not.toHaveTextContent(/Round 1 deadline/);
    expect(line).toHaveTextContent(/Round 3 (deadline passed|closes)/);
    expect(line).toHaveTextContent(/Reveal about/);
  });

  // R1 #18 (KEEP), D-123: the handover sheet stays and says what it is in one line.
  it("names what the handover sheet is in one line", async () => {
    await openMission("?demo=1&static=1&view=mission");
    expect(screen.getByRole("button", { name: "Handover sheet" })).toHaveAccessibleDescription(
      "Use the handover sheet when a co-host or a second computer takes over.",
    );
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
    // D-113: the card names the seed owner, never the track code.
    const card = screen.getByRole("region", {
      name: "Kwame's track needs someone",
    });
    expect(card).toHaveTextContent(
      "Kwame left. Round 3 has no one for Kwame's track. Choose another person, or the track goes on unchanged.",
    );
    expect(card).not.toHaveTextContent("SP6SB8");
    fireEvent.click(within(card).getByRole("button", { name: "Appoint a fill-in" }));
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    expect(within(dialog).getByText("Kwame's track")).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent("SP6SB8");
    expect(within(dialog).getByText("Round")).toBeInTheDocument();
    expect(within(dialog).getByText("3")).toBeInTheDocument();
  });

  it("adds no card for a hole that an assignment row already carries", async () => {
    await openMission("?demo=1&static=1&view=mission&state=quiet");
    expect(screen.queryByText(/needs someone/)).not.toBeInTheDocument();
  });
});

describe("terms link their definition (R1 #5)", () => {
  // scenario: Mission control links a domain term to its definition
  it("opens the seed definition from the Round 1 card", async () => {
    await openMission("?demo=1&static=1&view=mission&state=join-phase");
    const term = document.querySelector<HTMLButtonElement>(".seed-round-card [data-term='seed']");
    expect(term).not.toBeNull();
    fireEvent.click(term!);
    expect(document.querySelector(".seed-round-card [data-term-definition]")).not.toBeNull();
  });
});

describe("early joining in Draft", () => {
  // scenario: The host invites people before Round 1 opens
  it("shows the join command, the post action, and when the bot writes", async () => {
    await openMission("?demo=1&static=1&view=mission&state=seed-setup");
    const card = screen.getByRole("heading", { name: "Invite participants" }).closest("section")!;
    expect(card).toHaveTextContent("/swap join");
    expect(card).toHaveTextContent(
      /People can sign up now\. The bot writes to them when Round 1 opens\./,
    );
    expect(card).toHaveTextContent(/signed up so far\./);
    expect(card).not.toHaveTextContent(/Nobody can join|has not opened/);
    fireEvent.click(within(card).getByRole("button", { name: "Post the join message" }));
    expect(vi.mocked(postJoinMessage)).toHaveBeenCalledTimes(1);
    // R3 #8: the post holds the steps the screen shows; no seed deadline yet.
    expect(vi.mocked(postJoinMessage).mock.calls[0]![0]).not.toMatch(/seed deadline/);
  });
});
