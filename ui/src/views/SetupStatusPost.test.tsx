import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { SetupView } from "./Setup";
import { demoSetup } from "../data/demo";

// TODO(scenario): map "The host keeps one status post" after approval.
// MSW-196: the setup review carries the one toggle for the living status post.
// It starts on, it says what the post shows, and it saves with the event.
describe("status post toggle", () => {
  async function renderReview() {
    window.history.pushState({}, "", "/?step=review");
    const base = await demoSetup("default");
    // A saved event shows the review step; the locked page states the value
    // instead of the toggle, so this test unlocks the copy.
    const data = { ...base, locked: false };
    const onSave = vi.fn();
    render(
      <SetupView
        data={data}
        timezone="Europe/Stockholm"
        readiness={null}
        onAction={vi.fn()}
        onCreate={vi.fn()}
        onSave={onSave}
      />,
    );
    return { data, onSave };
  }

  it("is on by default and says what the post shows and hides", async () => {
    await renderReview();
    const toggle = screen.getByRole("switch", {
      name: /Keep a status post in the announcement channel/,
    });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText(/The bot edits one message/)).toHaveTextContent(
      /never names a person or a track/,
    );
  });

  it("states the locked value instead of a control that cannot save", async () => {
    const data = await demoSetup("default");
    window.history.pushState({}, "", "/?step=review");
    render(
      <SetupView
        data={data}
        timezone="Europe/Stockholm"
        readiness={null}
        onAction={vi.fn()}
        onCreate={vi.fn()}
        onSave={vi.fn()}
      />,
    );
    expect(
      screen.queryByRole("switch", { name: "Keep a status post in the announcement channel" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText(/On\. The setting is locked\./)).toBeInTheDocument();
  });

  it("saves the host's choice with the event", async () => {
    const { onSave } = await renderReview();
    fireEvent.click(
      screen.getByRole("switch", {
        name: /Keep a status post in the announcement channel/,
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(onSave).toHaveBeenCalled());
    const calls = onSave.mock.calls;
    expect(calls[calls.length - 1]?.[0].statusPost).toBe(false);
  });
});
