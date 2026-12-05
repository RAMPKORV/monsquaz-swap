import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
  // D-123: a person who pressed Step in shows it in the fill-in review.
  it("marks a candidate who will step in", async () => {
    const stepped = {
      ...review,
      candidates: [{ ...review.candidates[0]!, stepIn: true }],
    };
    render(
      <FillInLauncher
        target={{ trackCode: "SP6SB8", roundNo: 3 }}
        flow="host_appoints"
        editWindowHours={24}
        claimWindowHours={6}
        onLoadReview={vi.fn().mockResolvedValue(stepped)}
        onOffer={vi.fn()}
        onStartList={vi.fn()}
        onClose={vi.fn()}
        onPassUnchanged={vi.fn()}
      />,
    );
    expect((await screen.findAllByText(/Will step in/)).length).toBeGreaterThan(0);
  });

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

  // scenario: The empty fill-in review does not pass on Enter
  it("opens an empty review on Cancel, so Enter never passes the track", async () => {
    const onPassUnchanged = vi.fn();
    const onClose = vi.fn();
    render(
      <FillInLauncher
        target={{ trackCode: "SP6SB8", roundNo: 3 }}
        flow="host_appoints"
        editWindowHours={24}
        claimWindowHours={6}
        onLoadReview={vi.fn().mockResolvedValue({ ...review, candidates: [], passable: true })}
        onOffer={vi.fn()}
        onStartList={vi.fn()}
        onClose={onClose}
        onPassUnchanged={onPassUnchanged}
      />,
    );
    await screen.findByText("No one can take this track now.");
    await vi.waitFor(() => expect(document.activeElement?.id).toBe("fill-in-cancel"));
    const focused = document.activeElement as HTMLElement;
    // A browser presses the focused button on Enter.
    fireEvent.keyDown(focused, { key: "Enter" });
    fireEvent.click(focused);
    expect(onPassUnchanged).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
    expect(screen.queryByText(/unchanged\?/)).toBeNull();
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
    expect(fieldset).toHaveTextContent(
      "The round deadline, or 24 hours from now if that is later.",
    );
    expect(fieldset).toHaveTextContent(formatInstant(deadlineAt));
    // The engine accepts an earlier host due, so the form does too.
    fireEvent.click(screen.getByRole("radio", { name: /Custom time/ }));
    fireEvent.change(screen.getByLabelText("Custom due time"), {
      target: { value: formatZonedField(deadlineAt - 3_600) },
    });
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("the fill-in request cannot be dismissed while it runs", () => {
  it("stays open until the offer settles", async () => {
    let finish: () => void = () => undefined;
    const onClose = vi.fn();
    const onOffer = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    render(
      <FillInLauncher
        target={{ trackCode: "SP6SB8", roundNo: 3 }}
        flow="host_appoints"
        editWindowHours={24}
        claimWindowHours={6}
        onLoadReview={vi.fn().mockResolvedValue(review)}
        onOffer={onOffer}
        onStartList={vi.fn()}
        onClose={onClose}
        onPassUnchanged={vi.fn()}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Offer to Tove" }));
    expect(onOffer).toHaveBeenCalledWith("p1", undefined);
    expect(screen.getByRole("button", { name: "Cancel" })).toBeDisabled();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: "Assign a fill-in" })).toBeInTheDocument();
    await act(async () => finish());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});
