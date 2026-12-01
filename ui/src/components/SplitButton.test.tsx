// MSW-289 (D-098): a defaulted duration keeps one primary and gains a menu.
//
// - The primary label is the default and one press runs it.
// - The chevron opens a menu of alternatives, each with the same consequence
//   wording and the number substituted.
// - Enter or Space presses the default. Down or Alt+Down opens the menu.
//   Arrows move. Escape closes and returns the focus to the primary.
// - The last choice is remembered for the session, so the next card starts on
//   it. A fresh session starts on the default.
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SplitButton, resetRememberedHours } from "./SplitButton";

const label = (hours: number) => `Extend ${hours === 1 ? "1 hour" : `${hours} hours`}`;
const consequence = (hours: number) =>
  `The deadline moves ${hours === 1 ? "1 hour" : `${hours} hours`}. Nothing is marked missed.`;

function renderSplit(overrides: Partial<Parameters<typeof SplitButton>[0]> = {}) {
  const onChoose = vi.fn();
  render(
    <SplitButton
      actionId="extend-turn-deadline"
      memoryKey="turn-deadline"
      defaultHours={6}
      alternatives={[1, 3, 6, 12, 24]}
      label={label}
      consequence={consequence}
      onChoose={onChoose}
      variant="primary"
      icon="clock"
      custom={{ min: 1, max: 48 }}
      {...overrides}
    />,
  );
  return { onChoose };
}

function primary(name = "Extend 6 hours") {
  return screen.getByRole("button", { name });
}

function toggle() {
  return screen.getByRole("button", { name: "Other lengths" });
}

beforeEach(() => {
  resetRememberedHours();
});

describe("split button (MSW-289)", () => {
  it("presses the default with one click", () => {
    const { onChoose } = renderSplit();
    expect(primary()).toBeInTheDocument();
    expect(screen.getByText("The deadline moves 6 hours. Nothing is marked missed.")).toBeInTheDocument();
    fireEvent.click(primary());
    expect(onChoose).toHaveBeenCalledTimes(1);
    expect(onChoose).toHaveBeenCalledWith(6);
  });

  it("opens a real menu of alternatives with their consequences", () => {
    renderSplit();
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    fireEvent.click(toggle());
    const menu = screen.getByRole("menu", { name: "Other lengths" });
    expect(menu).toBeInTheDocument();
    const items = screen.getAllByRole("menuitem");
    expect(items.map((item) => item.textContent)).toEqual([
      "Extend 1 hourThe deadline moves 1 hour. Nothing is marked missed.",
      "Extend 3 hoursThe deadline moves 3 hours. Nothing is marked missed.",
      "Extend 6 hoursThe deadline moves 6 hours. Nothing is marked missed.",
      "Extend 12 hoursThe deadline moves 12 hours. Nothing is marked missed.",
      "Extend 24 hoursThe deadline moves 24 hours. Nothing is marked missed.",
    ]);
    expect(toggle()).toHaveAttribute("aria-expanded", "true");
  });

  it("sends the length the host chooses", () => {
    const { onChoose } = renderSplit();
    fireEvent.click(toggle());
    fireEvent.click(screen.getByRole("menuitem", { name: /Extend 1 hour/ }));
    expect(onChoose).toHaveBeenCalledWith(1);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("closes on Escape and returns the focus to the primary", () => {
    renderSplit();
    fireEvent.click(toggle());
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: /Extend 3 hours/ }), {
      key: "Escape",
    });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(document.activeElement).toBe(primary());
  });

  it("opens on Down and Alt+Down, and moves with the arrows", () => {
    renderSplit();
    fireEvent.keyDown(primary(), { key: "ArrowDown" });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(document.activeElement).toBe(screen.getAllByRole("menuitem")[0]);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(screen.getAllByRole("menuitem")[1]);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(screen.getAllByRole("menuitem")[0]);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    fireEvent.keyDown(toggle(), { key: "ArrowDown", altKey: true });
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  it("takes a custom length", () => {
    const { onChoose } = renderSplit();
    fireEvent.click(toggle());
    const field = screen.getByRole("spinbutton", { name: "Another length, in hours" });
    fireEvent.change(field, { target: { value: "8" } });
    fireEvent.click(screen.getByRole("button", { name: "Use 8 hours" }));
    expect(onChoose).toHaveBeenCalledWith(8);
  });

  it("remembers the choice across two cards in one session", () => {
    render(
      <>
        <SplitButton
          actionId="extend-turn-deadline"
          memoryKey="turn-deadline"
          defaultHours={6}
          alternatives={[1, 3, 6, 12, 24]}
          label={label}
          consequence={consequence}
          onChoose={() => undefined}
        />
        <SplitButton
          actionId="extend-turn-deadline"
          memoryKey="turn-deadline"
          defaultHours={6}
          alternatives={[1, 3, 6, 12, 24]}
          label={label}
          consequence={consequence}
          onChoose={() => undefined}
        />
      </>,
    );
    fireEvent.click(screen.getAllByRole("button", { name: "Other lengths" })[0]!);
    fireEvent.click(screen.getByRole("menuitem", { name: /Extend 1 hour/ }));
    // The first card now reads 1 hour, and so does the second.
    expect(screen.getAllByRole("button", { name: "Extend 1 hour" })).toHaveLength(2);
  });

  it("stays on the default when a fresh session starts", () => {
    resetRememberedHours();
    renderSplit();
    expect(primary()).toBeInTheDocument();
  });

  it("keeps the limit note over the consequence and turns the menu off", () => {
    renderSplit({ disabled: true, help: "A turn can be extended 2 times only." });
    expect(primary()).toBeDisabled();
    expect(toggle()).toBeDisabled();
    expect(screen.getByText("A turn can be extended 2 times only.")).toBeInTheDocument();
  });
});
