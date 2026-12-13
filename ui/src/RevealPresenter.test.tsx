// The reveal show: the version timeline, the seed and final audio, the
// credits, and the publish state that the reloaded package reports.
import { describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { RevealPackage } from "./types";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (value: string) => `preview://${value}`,
}));
vi.mock("./data/client", async (original) => {
  const actual = await original<typeof import("./data/client")>();
  return { ...actual, previewUrl: vi.fn(actual.previewUrl) };
});
import { previewUrl } from "./data/client";

function data(overrides: Partial<RevealPackage> = {}): RevealPackage {
  return {
    eventName: "Night Shift",
    eventState: "Reveal",
    published: true,
    publishBlockers: [],
    album: [
      {
        position: 1,
        trackCode: "SAAAA",
        title: "Midnight Draft",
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
        versions: [
          {
            version: 1,
            holderId: "user-ari",
            holderName: "Ari",
            role: "seed",
            round: null,
            fileId: "file-1",
            extension: "it",
            createdAt: 0,
            playable: true,
            finalVersion: false,
            extraMaterial: false,
          },
          {
            version: 2,
            holderId: "user-noor",
            holderName: "Noor",
            role: "edit",
            round: 0,
            fileId: "file-2",
            extension: "it",
            createdAt: 0,
            playable: true,
            finalVersion: true,
            extraMaterial: false,
          },
        ],
        stats: { edits: 1, fillIns: 0, skips: 0, contributors: 2 },
      },
    ],
    ...overrides,
  };
}

function show(pkg: RevealPackage, streamSafe = false) {
  render(
    <RevealView
      data={pkg}
      streamSafe={streamSafe}
      onStreamSafeChange={() => {}}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onAddComment={vi.fn().mockResolvedValue(undefined)}
      onRedact={vi.fn().mockResolvedValue(undefined)}
      onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
      onAction={() => {}}
      onExport={vi.fn().mockResolvedValue(undefined)}
      onGoToMission={() => {}}
      mode="Classic"
    />,
  );
}

function section(name: string): HTMLElement {
  return screen.getByRole("heading", { level: 2, name }).closest("section") as HTMLElement;
}

describe("the reveal presenter", () => {
  // scenario: The presenter shows the lineage and the audio
  it("shows the version timeline, the seed and final audio, and the credits", () => {
    show(data());
    const versions = section("Versions");
    expect(within(versions).getByText("Seed · v1")).toBeInTheDocument();
    expect(within(versions).getByText("Edit · v2")).toBeInTheDocument();
    const listen = section("Listen");
    expect(
      within(listen).getByLabelText(/^Seed \(Round 1\) audio preview, version 1/),
    ).toHaveAttribute("src", "preview://file-1");
    expect(within(listen).getByLabelText(/^Final audio preview, version 2/)).toHaveAttribute(
      "src",
      "preview://file-2",
    );
    const credits = section("Credits");
    expect(within(credits).getByText("Ari")).toBeInTheDocument();
    expect(within(credits).getByText("Noor")).toBeInTheDocument();
  });

  // scenario: The presenter shows the lineage and the audio
  it("says why no audio preview is available instead of showing empty players", () => {
    vi.mocked(previewUrl).mockReturnValue("");
    show(data());
    expect(screen.getByText("No audio preview is available here.")).toBeInTheDocument();
    expect(document.querySelector(".reveal-audio-grid")).toBeNull();
    vi.mocked(previewUrl).mockImplementation((fileId: string) => `preview://${fileId}`);
  });

  // scenario: The presenter shows the lineage and the audio
  it("hides the names in stream-safe mode", () => {
    show(data(), true);
    expect(within(section("Credits")).queryByText("Noor")).toBeNull();
    expect(within(section("Versions")).queryByText(/Noor/)).toBeNull();
  });

  // scenario: The reveal reports the package publish state
  it("does not say published and names the blockers when the package is not published", () => {
    show(
      data({
        eventState: "Active",
        published: false,
        publishBlockers: [
          {
            message: "Round 2: Ari's track has no file and no host pass.",
            trackCode: "SAAAA",
            roundNo: 2,
          },
        ],
      }),
    );
    expect(screen.getByText("Not published")).toBeInTheDocument();
    expect(screen.queryByText("Published")).toBeNull();
    expect(screen.queryByText(/The reveal is published/)).toBeNull();
    const blockers = section("Turns to resolve");
    expect(within(blockers).getByText(/no file and no host pass/)).toBeInTheDocument();
  });
});
