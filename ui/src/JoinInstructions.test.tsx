import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { JoinInstructions } from "./views/JoinInstructions";

describe("join card with an open schedule", () => {
  // The open schedule shows who edits which track code in each round. It
  // never shows seed owners, titles, or comments before the reveal (D-045).
  // scenario: An open schedule shows assignments only
  it("discloses the open schedule with what it shows and hides", () => {
    const { container } = render(
      <JoinInstructions formats={["it"]} maxMib={20} openSchedule />,
    );
    expect(screen.getByText(/This event uses an open schedule/)).toBeVisible();
    const text = container.textContent ?? "";
    expect(text).toContain(
      "Everyone can see who edits which track in each round.",
    );
    expect(text).toContain(
      "Seed owners, titles, and comments stay hidden until the reveal.",
    );
    expect(text).not.toMatch(/no anonymity|seed owners, editor names/);
  });

  it("states that the reveal arrives in DMs and in the reveal channel", () => {
    render(<JoinInstructions formats={["it"]} maxMib={20} />);
    expect(
      screen.getByText(
        /At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel\./,
      ),
    ).toBeVisible();
  });
});
