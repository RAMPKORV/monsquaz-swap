import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { demoSetup } from "../data/demo";
import { SetupView } from "./Setup";

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", "/");
});

describe("SetupView", () => {
  // scenario: Rotate both is refused
  it("offers the three rotation modes and never rotate both", async () => {
    window.history.replaceState({}, "", "/?step=2");
    render(<SetupView data={demoSetup("default")} onCreate={() => {}} />);
    const rotation = screen.getByLabelText("Rotation");
    expect(rotation).toBeInTheDocument();
    const options = within(rotation)
      .getAllByRole("option")
      .map((option) => option.textContent);
    expect(options).toEqual(["Participants", "Track pools", "Merge/re-split"]);
    expect(options).not.toContain("Both");
  });

  // scenario: The pack type controls the seed round
  it("removes the pack requirement for a no-pack event", async () => {
    window.history.replaceState({}, "", "/?step=1");
    render(<SetupView data={demoSetup("default")} onCreate={() => {}} />);
    const pack = screen.getByLabelText("Host pack");
    fireEvent.change(pack, { target: { value: "None" } });
    expect(
      screen.queryByRole("switch", { name: "Require the host pack" }),
    ).toBeNull();
    expect(
      screen.getByText("Not used for a no-pack event."),
    ).toBeInTheDocument();
  });

  it("explains that an optional pack can open without an upload", async () => {
    window.history.replaceState({}, "", "/?step=1");
    render(<SetupView data={demoSetup("default")} onCreate={() => {}} />);
    fireEvent.click(
      screen.getByRole("switch", { name: "Require the host pack" }),
    );
    expect(
      screen.getByText(
        "The seed round can open without a pack. Participants use their own template.",
      ),
    ).toBeInTheDocument();
  });

  it("shows the pack requirement on the review step", async () => {
    window.history.replaceState({}, "", "/?step=review");
    render(<SetupView data={demoSetup("default")} onCreate={() => {}} />);
    expect(screen.getByText("Pack requirement")).toBeInTheDocument();
    expect(screen.getByText("Required")).toBeInTheDocument();
    expect(screen.getByText("Rotation")).toBeInTheDocument();
  });

  it("loads a stored draft with a non-default pack and rotation", async () => {
    window.history.replaceState({}, "", "/?step=2");
    render(<SetupView data={demoSetup("setup-draft")} onCreate={() => {}} />);
    expect(
      (screen.getByLabelText("Rotation") as HTMLSelectElement).value,
    ).toBe("Track pools");
    window.history.replaceState({}, "", "/?step=1");
    cleanup();
    render(<SetupView data={demoSetup("setup-draft")} onCreate={() => {}} />);
    expect(
      (screen.getByLabelText("Host pack") as HTMLSelectElement).value,
    ).toBe("Samples only");
  });
});
