import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { SetupView } from "./Setup";
import { demoSetup } from "../data/demo";
import type { SetupData } from "../types";

// TODO(scenario): write the create-review scenarios in the scratchpad for
// approval before mapping them. The review shows every value the host typed.

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

beforeEach(() => {
  window.sessionStorage.clear();
  setUrl("?step=0");
});

async function renderSetup(
  scenario: "empty" | "default" | "published",
  options: { query?: string; edit?: (data: SetupData) => void } = {},
) {
  setUrl(options.query ?? "?step=0");
  const data = await demoSetup(scenario);
  options.edit?.(data);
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
  return data;
}

describe("the create review", () => {
  it("shows the event name with one Edit back to the name", async () => {
    await renderSetup("empty", {
      query: "?step=review",
      edit: (data) => {
        data.draft.name = "Winter Swap";
      },
    });
    const nameSection = screen.getByRole("region", { name: "Event name" });
    expect(within(nameSection).getByText("Winter Swap")).toBeInTheDocument();

    fireEvent.click(within(nameSection).getByRole("button", { name: "Edit Event name" }));
    expect(await screen.findByLabelText("Event name")).toHaveValue("Winter Swap");
  });

  it("calls the primary Review settings in every create case", async () => {
    await renderSetup("empty");
    expect(screen.getByRole("button", { name: "Review settings" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use the defaults" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Small · 3 tracks each" }));
    expect(screen.getByRole("button", { name: "Review settings" })).toBeInTheDocument();

    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Editing rounds"), { target: { value: "2" } });
    expect(screen.getByRole("button", { name: "Review settings" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use the defaults" })).toBeNull();
  });
});

describe("the locked setup", () => {
  it("shows the round window once, where the host can change it", async () => {
    await renderSetup("default");
    const lockedSettings = screen.getByRole("region", { name: "Locked settings" });
    expect(within(lockedSettings).queryByText("Round window")).toBeNull();
    expect(screen.getAllByText("Round window")).toHaveLength(1);
  });

  it("says the settings stay once after the reveal", async () => {
    await renderSetup("published");
    expect(screen.getAllByText(/no longer change|stay as they are/i)).toHaveLength(1);
  });

  it("leaves the length reason empty until the host picks one", async () => {
    await renderSetup("default");
    const reason = screen.getByLabelText("Why the length changes");
    expect(reason).toHaveValue("");
    fireEvent.change(reason, { target: { value: "holiday" } });
    expect(reason).toHaveValue("holiday");
  });
});

describe("the starter pack step", () => {
  it("names the requirement and hides it for a reference track", async () => {
    await renderSetup("empty");
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    expect(
      screen.getByRole("switch", { name: "A pack is required before Round 1 opens" }),
    ).toHaveAttribute("aria-checked", "true");
    expect(screen.queryByText("Starter pack review")).toBeNull();

    fireEvent.change(screen.getByLabelText("Starter pack type"), {
      target: { value: "Reference track" },
    });
    expect(
      screen.queryByRole("switch", { name: "A pack is required before Round 1 opens" }),
    ).toBeNull();
  });

  it("previews the pack message that participants receive", async () => {
    await renderSetup("empty", { query: "?step=review" });
    expect(screen.getByText("Preview the pack message")).toBeInTheDocument();
    expect(screen.getByText(/Open the zip and load the template/)).toBeInTheDocument();
  });

  it("previews the reference track message without its audio", async () => {
    await renderSetup("empty", {
      query: "?step=review",
      edit: (data) => {
        data.draft.packType = "Reference track";
      },
    });
    expect(screen.getAllByText(/Do not use its audio/).length).toBeGreaterThan(0);
  });
});

describe("the derived shape line", () => {
  it("says how many tracks each person edits", async () => {
    await renderSetup("empty");
    fireEvent.click(screen.getByRole("button", { name: "Small · 3 tracks each" }));
    expect(
      screen.getByText("4 rounds · 3 editing rounds · each person edits at most 3 tracks"),
    ).toBeVisible();
  });
});
