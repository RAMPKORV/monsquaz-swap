// The reveal header always states whether names are visible, and the stream-safe
// note lists what stays on screen.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { RevealView, revealChannelWarning } from "./views/Reveal";
import type { Decision, RevealAlbumTrack, RevealPackage } from "./types";

function track(): RevealAlbumTrack {
  return {
    position: 1,
    trackCode: "S4K2M",
    title: "Low Tide",
    seedOwnerId: "user-ari",
    seedOwnerName: "Ari",
    credits: [
      {
        round: 0,
        participantId: "user-noor",
        displayName: "Noor",
        status: "Submitted",
        fillIn: false,
      },
    ],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  };
}

function packageWith(published: boolean, eventState?: string): RevealPackage {
  return {
    eventName: "The long way around",
    eventState: eventState ?? (published ? "Reveal" : "Active"),
    published,
    publishBlockers: [],
    album: [track()],
  };
}

function renderReveal(
  streamSafe: boolean,
  published = false,
  channelWarning: string | null = null,
  eventState?: string,
  revealChannelName?: string,
  onAction: (message: string) => void = () => undefined,
) {
  render(
    <RevealView
      data={packageWith(published, eventState)}
      streamSafe={streamSafe}
      channelWarning={channelWarning}
      revealChannelName={revealChannelName}
      onStreamSafeChange={() => undefined}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onAddComment={vi.fn().mockResolvedValue(undefined)}
      onRedact={vi.fn().mockResolvedValue(undefined)}
      onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
      onAction={onAction}
      onExport={vi.fn().mockResolvedValue(undefined)}
      onGoToMission={() => undefined}
    />,
  );
}

describe("the published reveal", () => {
  it("names the channel and offers the next action", () => {
    const onAction = vi.fn();
    renderReveal(false, true, null, "Reveal", "swap-reveal", onAction);
    expect(screen.getByText("The album is in #swap-reveal.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Back to mission control" }));
    expect(onAction).toHaveBeenCalledWith("Back to mission control");
  });
});

describe("the publish gate follows the event state", () => {
  // scenario: A signup event cannot publish the reveal
  it("does not offer a publish during signup", () => {
    renderReveal(false, false, null, "Signup");
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeDisabled();
    expect(screen.queryByText(/Publishing stays available/)).toBeNull();
  });
});

describe("the reveal channel warning", () => {
  it("derives the announcement and host overlaps", () => {
    expect(
      revealChannelWarning({
        revealChannelId: "announcements",
        announcementChannelId: "announcements",
        hostChannelId: "",
      }),
    ).toContain("announcement channel");
    expect(
      revealChannelWarning({
        revealChannelId: "host",
        announcementChannelId: "announcements",
        hostChannelId: "host",
      }),
    ).toContain("host channel");
    expect(
      revealChannelWarning({
        revealChannelId: "reveal",
        announcementChannelId: "announcements",
        hostChannelId: "host",
      }),
    ).toBeNull();
  });

  it("names the overlap before the publish", () => {
    renderReveal(
      false,
      false,
      "The reveal posts to the announcement channel. A separate reveal channel keeps the album easy to find.",
    );
    expect(
      screen.getByText(
        "The reveal posts to the announcement channel. A separate reveal channel keeps the album easy to find.",
      ),
    ).toBeInTheDocument();
  });

  it("is gone after the publish", () => {
    renderReveal(false, true, "The reveal posts to the host channel.");
    expect(screen.queryByText("The reveal posts to the host channel.")).toBeNull();
  });
});

describe("the names state is always visible", () => {
  it.each([false, true])("shows the visible chip before the publish (%s)", (published) => {
    renderReveal(false, published);
    expect(screen.getByText("Names visible")).toBeInTheDocument();
    expect(screen.queryByText("Names hidden")).toBeNull();
  });

  it("shows the hidden chip in stream-safe mode", () => {
    renderReveal(true);
    expect(screen.getByText("Names hidden")).toBeInTheDocument();
    expect(screen.queryByText("Names visible")).toBeNull();
  });

  // D-134: a note never names a control that lives outside it.
  it("states the names state without pointing at a control elsewhere", () => {
    renderReveal(false);
    expect(
      screen.getByText("Participant names and the host tools are visible on this screen."),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Choose Hide names/)).toBeNull();
  });

  // The toggle help once said "Hides participant names" while the names were
  // on screen.
  it.each([
    { streamSafe: false, state: "Participant names are visible on this screen." },
    { streamSafe: true, state: "Participant names are hidden on this screen." },
  ])("describes the current state for streamSafe=$streamSafe", ({ streamSafe, state }) => {
    renderReveal(streamSafe);
    expect(document.getElementById("stream-safe-help")).toHaveTextContent(state);
  });
});

describe("the stream-safe note lists what stays visible", () => {
  it.each([
    { streamSafe: true, published: false },
    { streamSafe: true, published: true },
  ])(
    "names the titles and the seed owner words (published=$published)",
    ({ streamSafe, published }) => {
      renderReveal(streamSafe, published);
      const note = screen.getByText(/names are hidden on this screen only/i);
      expect(note).toHaveTextContent(/Titles and “Seed owner” stay visible/);
    },
  );
});

describe("the host comment author", () => {
  it("starts on Host (you)", () => {
    renderReveal(false);
    const author = screen.getByLabelText("Author") as HTMLSelectElement;
    expect(within(author).getByRole("option", { name: "Host (you)" })).toBeInTheDocument();
    expect(author.value).toBe("host");
  });
});

// D-127: every blocker line goes through the same mask, including a queue
// track that has no track code and a holder who never submitted.
describe("stream-safe publish blockers", () => {
  function renderBlocked(data: Partial<RevealPackage>, decisions: Decision[] = []) {
    render(
      <RevealView
        data={{ ...packageWith(false), ...data }}
        streamSafe
        mode="Classic"
        decisions={decisions}
        onStreamSafeChange={() => undefined}
        onSetTitle={vi.fn().mockResolvedValue(undefined)}
        onAddComment={vi.fn().mockResolvedValue(undefined)}
        onRedact={vi.fn().mockResolvedValue(undefined)}
        onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
        onAction={() => undefined}
        onExport={vi.fn().mockResolvedValue(undefined)}
        onGoToMission={() => undefined}
      />,
    );
  }

  it("masks a queue blocker that names a seed owner and has no code", () => {
    renderBlocked({
      people: ["Ari", "Hana"],
      publishBlockers: [
        { message: "Ari's track still needs a turn.", trackCode: null, roundNo: null },
        { message: "Hana's track still needs a turn.", trackCode: null, roundNo: null },
      ],
    });
    const blockers = document.getElementById("publish-blockers")!;
    expect(blockers.textContent ?? "").toContain("A track still needs a turn.");
    expect(blockers.textContent ?? "").not.toMatch(/Ari|Hana/);
  });

  it("masks a classic blocker that names an unseeded fill-in holder", () => {
    renderBlocked({
      people: ["Ari", "Hana"],
      publishBlockers: [
        {
          message: "Hana has not submitted the track for Round 3.",
          trackCode: "S9X2Q",
          roundNo: 3,
        },
      ],
    });
    const blockers = document.getElementById("publish-blockers")!;
    expect(blockers.textContent ?? "").not.toMatch(/Hana/);
    expect(blockers.textContent ?? "").toContain("A person has not submitted");
  });

  it("masks the missed-turn dialog holder name", () => {
    renderBlocked(
      {
        people: ["Ari", "Noor"],
        publishBlockers: [{ message: "Noor missed the deadline.", trackCode: "S9X2Q", roundNo: 3 }],
      },
      [
        {
          id: "deadline",
          kind: "Deadline",
          title: "",
          detail: "",
          due: "",
          actionLabel: "Review",
          trackCode: "S9X2Q",
          roundNo: 3,
          holderName: "Noor",
          holderId: "u-noor",
        },
      ],
    );
    fireEvent.click(screen.getByRole("button", { name: "Mark missed…" }));
    const dialog = screen.getByRole("dialog", { name: "Mark the turn missed?" });
    expect(dialog.textContent ?? "").toContain("Missed turn: this person");
    expect(dialog.textContent ?? "").not.toMatch(/Noor/);
  });
});
