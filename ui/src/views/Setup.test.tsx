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
  it("disables the pack requirement for a no-pack event", async () => {
    window.history.replaceState({}, "", "/?step=1");
    render(<SetupView data={demoSetup("default")} onCreate={() => {}} />);
    const pack = screen.getByLabelText("Host pack");
    fireEvent.change(pack, { target: { value: "None" } });
    const requirement = screen.getByRole("switch", {
      name: "Require the host pack",
    });
    expect(requirement).toBeDisabled();
    expect(requirement).not.toBeChecked();
  });
});
