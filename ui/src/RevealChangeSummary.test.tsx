// MSW-292 (D-102, D-100): the host's reveal page says what each version holds
// and what its editor changed. The names that are new in a version show only
// while names are visible: they are where a host sees a name that gives a
// person away, so the stream-safe view leaves them out.
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { VersionSummary } from "./views/Reveal";

const measured = {
  length: "3:04",
  change: "12 s longer · 1 sample added",
  newNames: ["Riser", "Vox lead"],
  summarised: true,
};

describe("version summary (MSW-292)", () => {
  // scenario: The reveal page shows what each edit changed
  it("shows the length, the change, and the new names", () => {
    render(<VersionSummary summary={measured} showNames />);
    expect(screen.getByText("3:04 · 12 s longer · 1 sample added")).toBeInTheDocument();
    expect(screen.getByText("New names:")).toBeInTheDocument();
    expect(screen.getByText("Riser")).toBeInTheDocument();
    expect(screen.getByText("Vox lead")).toBeInTheDocument();
    expect(document.querySelectorAll(".reveal-lineage__names li")).toHaveLength(2);
  });

  // scenario: A long new-name list unfolds after six
  it("keeps a long list short until Show all is opened", () => {
    const names = Array.from({ length: 10 }, (_, index) => `Name ${index + 1}`);
    render(<VersionSummary summary={{ ...measured, newNames: names }} showNames />);
    expect(
      document.querySelectorAll(".reveal-lineage__names")[0]?.querySelectorAll("li"),
    ).toHaveLength(6);
    expect(screen.getByText("Show all 10 names")).toBeInTheDocument();
  });

  it("says New name for one name", () => {
    render(<VersionSummary summary={{ ...measured, newNames: ["Riser"] }} showNames />);
    expect(screen.getByText("New name:")).toBeInTheDocument();
    expect(screen.getByText("Riser")).toBeInTheDocument();
  });

  // scenario: The stream-safe reveal page shows no new name
  it("leaves the names out while names are hidden", () => {
    render(<VersionSummary summary={measured} showNames={false} />);
    expect(screen.getByText("3:04 · 12 s longer · 1 sample added")).toBeInTheDocument();
    expect(screen.queryByText(/New names?:/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Riser/)).not.toBeInTheDocument();
  });

  it("shows only the length for a seed", () => {
    render(
      <VersionSummary
        summary={{ length: "1:12", change: null, newNames: [], summarised: true }}
        showNames
      />,
    );
    expect(screen.getByText("1:12")).toBeInTheDocument();
  });

  // scenario: A file that the bot could not measure shows no number
  it("says Not measured and shows no number for a file with no facts", () => {
    const { container } = render(
      <VersionSummary
        summary={{ length: null, change: null, newNames: [], summarised: false }}
        showNames
      />,
    );
    expect(screen.getByText("Not measured")).toBeInTheDocument();
    expect(container.textContent).not.toMatch(/\d/);
  });

  it("renders nothing for a version from an older app with no summary", () => {
    const { container } = render(<VersionSummary summary={undefined} showNames />);
    expect(container).toBeEmptyDOMElement();
    const empty = render(
      <VersionSummary
        summary={{ length: null, change: null, newNames: [], summarised: true }}
        showNames
      />,
    );
    expect(empty.container).toBeEmptyDOMElement();
  });
});
