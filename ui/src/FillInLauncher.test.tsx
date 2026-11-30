import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { FillInLauncher } from "./FillInLauncher";
import type { FillInReview } from "./types";

const review: FillInReview = {
  candidates: [
    {
      participantId: "p1",
      displayName: "Tove",
      seen: 2,
      cap: 20,
      tier: "volunteer",
      edits: 2,
    },
  ],
  passable: false,
  ineligible: [
    {
      participantId: "p2",
      displayName: "Kwame",
      seen: 12,
      cap: 12,
      edits: 12,
      reason: "the person reached the claim cap",
    },
  ],
};

describe("FillInLauncher", () => {
  it("gives the ineligible disclosure a visible marker", async () => {
    render(
      <FillInLauncher
        target={{ trackCode: "SP6SB8", roundNo: 3 }}
        flow="host_appoints"
        editWindowHours={24}
        claimWindowHours={6}
        onLoadReview={vi.fn().mockResolvedValue(review)}
        onOffer={vi.fn()}
        onStartList={vi.fn()}
        onClose={vi.fn()}
        onPassUnchanged={vi.fn()}
      />,
    );
    const summary = await screen.findByText("1 person cannot take it now");
    const disclosure = summary.closest("summary");
    expect(disclosure).not.toBeNull();
    expect(disclosure?.querySelector("svg")).not.toBeNull();
  });
});
