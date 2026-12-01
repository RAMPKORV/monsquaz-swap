// MSW-282: a version that a rewind replaced is extra material (a B-side),
// not an ordinary edit. The presenter says so.
import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { RevealPackage, RevealVersion } from "./types";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (value: string) => value,
}));

function version(
  value: number,
  finalVersion: boolean,
  extraMaterial: boolean,
): RevealVersion {
  return {
    version: value,
    holderId: "user-noor",
    holderName: "Noor",
    role: "edit",
    round: 0,
    fileId: `file-${value}`,
    extension: "it",
    createdAt: 0,
    playable: true,
    finalVersion,
    extraMaterial,
  };
}

const data: RevealPackage = {
  eventName: "The long way around",
  eventState: "Active",
  published: false,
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
        version(2, false, true),
        version(3, true, false),
      ],
      stats: { edits: 1, fillIns: 0, skips: 0, contributors: 2 },
    },
  ],
};

describe("the presenter marks a B-side", () => {
  it("shows the discarded version as extra material", () => {
    render(
      <RevealView
        data={data}
        streamSafe={false}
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
    const label = screen.getByText(/Extra material/);
    expect(label).toHaveTextContent("Extra material · v2");
    expect(label).not.toHaveTextContent("Edit");
    expect(screen.getByText(/kept as a B-side/)).toBeVisible();
    // The final version is still an ordinary edit.
    expect(screen.getByText(/Edit · v3/)).toBeVisible();
  });
});
