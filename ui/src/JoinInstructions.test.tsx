import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { JoinInstructions } from "./views/JoinInstructions";

describe("join card post failure", () => {
  it("calls an already posted message posted, not a copy failure", async () => {
    const onPost = vi.fn().mockResolvedValue(false);
    render(<JoinInstructions formats={["it"]} maxMib={20} onPost={onPost} />);
    fireEvent.click(screen.getByRole("button", { name: "Post the join message" }));
    expect(
      await screen.findByText("The message was already in the announcement channel."),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Could not copy/)).toBeNull();
    expect(screen.queryByText(/not posted/)).toBeNull();
  });

  it("names a real post failure", async () => {
    const onPost = vi.fn().mockRejectedValue(new Error("Discord did not answer"));
    render(<JoinInstructions formats={["it"]} maxMib={20} onPost={onPost} />);
    fireEvent.click(screen.getByRole("button", { name: "Post the join message" }));
    expect(
      await screen.findByText("The message was not posted. Copy the text and post it yourself."),
    ).toBeInTheDocument();
  });
});

describe("join card with an open schedule", () => {
  // The open schedule shows who edits which track code in each round. It
  // never shows seed owners, titles, or comments before the reveal (D-045).
  // scenario: An open schedule shows assignments only
  // scenario: Open schedule discloses the visible assignments
  it("discloses the open schedule with what it shows and hides", () => {
    const { container } = render(<JoinInstructions formats={["it"]} maxMib={20} openSchedule />);
    expect(screen.getByText(/This event uses an open schedule/)).toBeVisible();
    const text = container.textContent ?? "";
    expect(text).toContain("everyone can see who edits which track in each round.");
    // D-114: the open schedule is not anonymous, and the card says so.
    expect(text).toContain("It is not anonymous between participants");
    expect(text).not.toContain("stay hidden until the reveal");
    expect(text).not.toMatch(/no anonymity|seed owners, editor names/);
  });

  it("states that the reveal arrives in DMs and in the reveal channel", () => {
    render(<JoinInstructions formats={["it"]} maxMib={20} />);
    expect(
      screen.getAllByText(
        /At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel\./,
      )[0],
    ).toBeVisible();
  });

  // scenario: A closed join card shows no join step
  // TODO(scenario): map "A closed join card sells no join" after approval.
  it("sells no join when the card is closed", () => {
    const { container } = render(
      <JoinInstructions
        formats={["it"]}
        maxMib={20}
        open={false}
        detail="The participants are fixed. Nobody can join now."
        seedStep={null}
      />,
    );
    const text = container.textContent ?? "";
    expect(text).not.toContain("Run this in the server");
    expect(text).not.toContain("/swap join");
    expect(text).not.toMatch(/starter pack|seed deadline/i);
    // The formats stay as the record of what people could send.
    expect(text).toContain(".it");
  });

  // scenario: The join card stops the retry advice while the bot is online
  it("drops the run-it-again advice while the bot is online", () => {
    render(<JoinInstructions formats={["it"]} maxMib={20} botOnline />);
    expect(screen.queryByText(/run it again/i)).toBeNull();
    expect(screen.getAllByText("/swap join")).toHaveLength(1);
  });

  // scenario: The join card keeps the retry advice while the bot is not online
  it("keeps the run-it-again advice while the bot is not online", () => {
    render(<JoinInstructions formats={["it"]} maxMib={20} />);
    expect(screen.getAllByText(/If the bot does not answer within a minute/i)[0]).toBeVisible();
  });

  // MSW-284: the join card names the host link for a second account.
  it("says that a second account must be linked by the host", () => {
    render(<JoinInstructions formats={["it"]} maxMib={20} />);
    expect(
      screen.getByText(
        "A second account counts as you only after the host links it. Ask the host before you join with another account.",
      ),
    ).toBeVisible();
  });
});
