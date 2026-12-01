// MSW-289 (D-098): a defaulted duration keeps one primary and gains a menu.
//
// - The primary label is the default and one press runs it.
// - The chevron opens a menu of the registered lengths. The menu states the
//   consequence once; an item differs only by its number.
// - Enter or Space presses the default. Down or Alt+Down opens the menu.
//   Arrows move. Escape closes and returns the focus to the primary.
// - The last choice is remembered for the session, so the next card starts on
//   it. A fresh session starts on the default.
// - The free field takes the range that the registry names, and nothing else.
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { durationOf } from "../contract/actions";
import { SplitButton, resetRememberedHours } from "./SplitButton";

const ACTION = "extend-turn-deadline";
const label = (hours: number) => `Extend ${hours === 1 ? "1 hour" : `${hours} hours`}`;
const consequence = (hours: number) =>
  `The deadline moves ${hours === 1 ? "1 hour" : `${hours} hours`}. Nothing is marked missed.`;
const MENU_CONSEQUENCE = "The deadline moves by the length you choose. Nothing is marked missed.";

function renderSplit(overrides: Partial<Parameters<typeof SplitButton>[0]> = {}) {
  const onChoose = vi.fn();
  render(
    <SplitButton
      actionId={ACTION}
      label={label}
      consequence={consequence}
      menuConsequence={MENU_CONSEQUENCE}
      onChoose={onChoose}
      variant="primary"
      icon="clock"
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
  // TODO(scenario): The deadline card extends by the default with one press (D-098, proposal pending approval)
  it("presses the default with one click", () => {
    const { onChoose } = renderSplit();
    expect(primary()).toHaveAccessibleDescription(
      "The deadline moves 6 hours. Nothing is marked missed.",
    );
    fireEvent.click(primary());
    expect(onChoose).toHaveBeenCalledTimes(1);
    expect(onChoose).toHaveBeenCalledWith(6);
  });

  // TODO(scenario): The deadline card offers other lengths in a menu (D-098, proposal pending approval)
  it("opens a real menu of the registered lengths and says the consequence once", () => {
    renderSplit();
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    fireEvent.click(toggle());
    const menu = screen.getByRole("menu", { name: "Other lengths" });
    expect(menu).toHaveAccessibleDescription(MENU_CONSEQUENCE);
    expect(screen.getAllByText(MENU_CONSEQUENCE)).toHaveLength(1);
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Extend 1 hour",
      "Extend 3 hours",
      "Extend 6 hoursDefault",
      "Extend 12 hours",
      "Extend 24 hours",
    ]);
    expect(durationOf(ACTION).alternatives).toEqual([1, 3, 6, 12, 24]);
    expect(toggle()).toHaveAttribute("aria-expanded", "true");
  });

  it("opens on the current length, so Enter repeats it", () => {
    renderSplit();
    fireEvent.click(toggle());
    expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: /Extend 6 hours/ }));
  });

  it("sends the length the host chooses", () => {
    const { onChoose } = renderSplit();
    fireEvent.click(toggle());
    fireEvent.click(screen.getByRole("menuitem", { name: "Extend 1 hour" }));
    expect(onChoose).toHaveBeenCalledWith(1);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("closes on Escape and returns the focus to the primary", () => {
    renderSplit();
    fireEvent.click(toggle());
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Extend 3 hours" }), {
      key: "Escape",
    });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(document.activeElement).toBe(primary());
  });

  it("opens on Down and Alt+Down, and moves with the arrows", () => {
    renderSplit();
    fireEvent.keyDown(primary(), { key: "ArrowDown" });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    const items = screen.getAllByRole("menuitem");
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(items[3]);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(document.activeElement!, { key: "End" });
    expect(document.activeElement).toBe(items[4]);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(items[0]);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    fireEvent.keyDown(toggle(), { key: "ArrowDown", altKey: true });
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  // TODO(scenario): The deadline card takes another whole length (D-098, proposal pending approval)
  it("takes another whole length inside the registered range", () => {
    const { onChoose } = renderSplit();
    fireEvent.click(toggle());
    const field = screen.getByRole("spinbutton", { name: "Another length, in hours" });
    expect(field).toHaveAccessibleDescription("A whole number from 1 to 168. 168 hours is 7 days.");
    expect(screen.getByRole("button", { name: "Use this length" })).toBeDisabled();
    for (const bad of ["0", "169", "2.5", "-3"]) {
      fireEvent.change(field, { target: { value: bad } });
      expect(field).toHaveAttribute("aria-invalid", "true");
      expect(screen.getByRole("button", { name: "Use this length" })).toBeDisabled();
    }
    fireEvent.change(field, { target: { value: "8" } });
    expect(field).toHaveAttribute("aria-invalid", "false");
    fireEvent.click(screen.getByRole("button", { name: "Extend 8 hours" }));
    expect(onChoose).toHaveBeenCalledWith(8);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    // The chosen length is the next default of the session.
    expect(primary("Extend 8 hours")).toBeInTheDocument();
  });

  it("leaves the arrows to the number while the free field has the focus", () => {
    renderSplit();
    fireEvent.click(toggle());
    const field = screen.getByRole("spinbutton", { name: "Another length, in hours" });
    field.focus();
    fireEvent.keyDown(field, { key: "ArrowDown" });
    expect(document.activeElement).toBe(field);
  });

  // TODO(scenario): The Extend button keeps the last length for the session (D-098, proposal pending approval)
  it("remembers the choice across two cards in one session", () => {
    render(
      <>
        {[1, 2].map((card) => (
          <SplitButton
            key={card}
            actionId={ACTION}
            label={label}
            consequence={consequence}
            menuConsequence={MENU_CONSEQUENCE}
            onChoose={() => undefined}
          />
        ))}
      </>,
    );
    fireEvent.click(screen.getAllByRole("button", { name: "Other lengths" })[0]!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Extend 1 hour" }));
    // The first card now reads 1 hour, and so does the second.
    expect(screen.getAllByRole("button", { name: "Extend 1 hour" })).toHaveLength(2);
    // The menu marks the length it starts on.
    fireEvent.click(screen.getAllByRole("button", { name: "Other lengths" })[1]!);
    expect(screen.getByRole("menuitem", { name: /Extend 1 hour/ })).toHaveTextContent("Last used");
    expect(screen.getByRole("menuitem", { name: /Extend 6 hours/ })).not.toHaveTextContent(
      "Default",
    );
  });

  it("stays on the default when a fresh session starts", () => {
    resetRememberedHours();
    renderSplit();
    expect(primary()).toBeInTheDocument();
  });

  it("keeps the limit note over the consequence and turns the menu off", () => {
    renderSplit({
      disabled: true,
      help: "A turn can be extended 2 times only.",
      defaultOpen: true,
    });
    expect(primary()).toBeDisabled();
    expect(toggle()).toBeDisabled();
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(primary()).toHaveAccessibleDescription("A turn can be extended 2 times only.");
    fireEvent.keyDown(primary(), { key: "ArrowDown" });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("refuses an action that the registry does not name as a duration", () => {
    const quiet = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(() => renderSplit({ actionId: "lock-roster" })).toThrow(
      '"lock-roster" is not a registered duration action.',
    );
    quiet.mockRestore();
  });
});
