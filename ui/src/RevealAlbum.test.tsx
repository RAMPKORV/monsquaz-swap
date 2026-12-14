// MSW-000: at 20 tracks the album must scroll on its own. The sticky card
// once grew past the fold, so every row below it was unreachable.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { RevealAlbumTrack, RevealPackage } from "./types";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const source = readFileSync(join(ui, "src/views/_reveal.scss"), "utf8");

/** The declarations of one SCSS block, with nested blocks removed. */
function rule(selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, `${selector} is not in _reveal.scss`).toBeGreaterThan(-1);
  const open = source.indexOf("{", start);
  let depth = 0;
  for (let at = open; at < source.length; at += 1) {
    if (source[at] === "{") depth += 1;
    if (source[at] === "}") {
      depth -= 1;
      if (depth === 0) return source.slice(open + 1, at);
    }
  }
  throw new Error(`${selector} has no closing brace`);
}

function track(position: number): RevealAlbumTrack {
  return {
    position,
    trackCode: `S${String(position).padStart(5, "0")}`,
    title: `Track ${position}`,
    seedOwnerId: `user-${position}`,
    seedOwnerName: "Ari",
    credits: [],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  };
}

function packageWith(album: RevealAlbumTrack[]): RevealPackage {
  return {
    eventName: "The long way around",
    eventState: "Active",
    published: false,
    publishBlockers: [],
    album,
  };
}

describe("the album scrolls when it overflows", () => {
  it("bounds the sticky card to the viewport", () => {
    expect(rule(".reveal-album")).toContain("max(240px, calc(100dvh - 32px))");
  });

  it("gives the row list its own scroll", () => {
    expect(rule(".reveal-album__list")).toMatch(/overflow-y:\s*auto/);
    expect(rule(".reveal-album__list")).toMatch(/min-height:\s*0/);
  });

  it("keeps every row of a 20-track album in the list", () => {
    const album = Array.from({ length: 20 }, (_, index) => track(index + 1));
    render(
      <RevealView
        data={packageWith(album)}
        streamSafe={false}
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
    const list = screen.getByRole("navigation", { name: "Album order" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(20);
    expect(rows[19]).toHaveTextContent("Track 20");
  });
});

describe("album marks", () => {
  // TODO(scenario): map "The album marks the track a publish blocker names" after approval.
  it("marks the track that a publish blocker names", () => {
    const album = [track(1), track(2)];
    render(
      <RevealView
        data={{
          ...packageWith(album),
          publishBlockers: [
            {
              message: "Ari's track still needs a turn.",
              trackCode: album[1]!.trackCode,
              roundNo: 2,
            },
          ],
        }}
        streamSafe={false}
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
    const list = screen.getByRole("navigation", { name: "Album order" });
    const rows = within(list).getAllByRole("button");
    expect(within(rows[0]!).getByText("Ready")).toBeInTheDocument();
    expect(within(rows[1]!).getByText("Blocked")).toBeInTheDocument();
  });
});

describe("blocker counts", () => {
  it("counts a blocker with no track in the turn total", () => {
    render(
      <RevealView
        data={{
          ...packageWith([track(1)]),
          publishBlockers: [
            {
              message: "Round 2 has not opened yet.",
              trackCode: null,
              roundNo: null,
            },
          ],
        }}
        streamSafe={false}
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
    const card = screen.getByRole("heading", { name: "Turns to resolve" }).closest("section")!;
    expect(within(card).getByText("1 round")).toBeInTheDocument();
    expect(within(card).getByText(/Round 2 has not opened yet\./)).toBeInTheDocument();
  });
});

describe("album keyboard", () => {
  it("keeps one tab stop and moves between tracks with the arrow keys", () => {
    const album = Array.from({ length: 20 }, (_, index) => track(index + 1));
    render(
      <RevealView
        data={packageWith(album)}
        streamSafe={false}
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
    const list = screen.getByRole("navigation", { name: "Album order" });
    const rows = within(list).getAllByRole("button");
    expect(rows.filter((row) => row.tabIndex === 0)).toHaveLength(1);
    rows[0]!.focus();
    fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
    expect(rows[1]).toHaveFocus();
  });
});
