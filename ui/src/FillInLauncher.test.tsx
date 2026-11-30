import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { FillInLauncher } from "./FillInLauncher";
import type { FillInReview } from "./types";
import { formatInstant, formatZonedField, nowSecs } from "./format";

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

  // TODO(scenario): map "A fill-in due time is never earlier than the round deadline" after approval.
  it("prefills the round deadline and refuses an earlier custom time", async () => {
    const deadlineAt = nowSecs() + 48 * 3_600;
    render(
      <FillInLauncher
        target={{ trackCode: "SP6SB8", roundNo: 3, deadlineAt }}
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
    // The default due time is the round deadline, not the shorter edit window.
    const fieldset = (await screen.findByRole("group", { name: "Due time" })) as HTMLElement;
    expect(fieldset).toHaveTextContent("The round deadline, or 24 hours from now if that is later.");
    expect(fieldset).toHaveTextContent(formatInstant(deadlineAt));
    // Custom time cannot go back before the round deadline.
    fireEvent.click(screen.getByRole("radio", { name: /Custom time/ }));
    fireEvent.change(screen.getByLabelText("Custom due time"), {
      target: { value: formatZonedField(deadlineAt - 3_600) },
    });
    expect(
      screen.getByRole("alert"),
    ).toHaveTextContent("Choose a due time after the round deadline.");
  });
});
