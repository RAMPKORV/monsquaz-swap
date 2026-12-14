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

  // scenario: Advanced stays open while the host types a maximum
  it("keeps Advanced open with a query-open disclosure while typing", async () => {
    await renderSetup("empty", { query: "?step=0&advanced=1" });
    const details = screen
      .getByText("Advanced", { selector: "summary" })
      .closest("details") as HTMLDetailsElement;
    expect(details.open).toBe(true);
    const input = screen.getByLabelText("Maximum rounds (optional)");
    fireEvent.change(input, { target: { value: "1" } });
    fireEvent.change(input, { target: { value: "10" } });
    expect(details.open).toBe(true);
  });

  it("keeps Advanced open while the host types a multi-digit maximum", async () => {
    await renderSetup("empty");
    const details = screen
      .getByText("Advanced", { selector: "summary" })
      .closest("details") as HTMLDetailsElement;
    details.open = true;
    const input = screen.getByLabelText("Maximum rounds (optional)");
    fireEvent.change(input, { target: { value: "1" } });
    fireEvent.change(input, { target: { value: "10" } });
    expect(details.open).toBe(true);
  });

  it("calls the primary Review settings in every create case", async () => {
    await renderSetup("empty");
    expect(screen.getByRole("button", { name: "Review settings" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use the defaults" })).toBeNull();

    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Maximum rounds (optional)"), {
      target: { value: "3" },
    });
    expect(screen.getByRole("button", { name: "Review settings" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use the defaults" })).toBeNull();
  });
});

describe("the locked setup", () => {
  // D-122: one page for create and edit; a locked field is read-only.
  // scenario: A locked event shows the setup page with read-only fields
  it("shows the round window once, where the host can change it", async () => {
    await renderSetup("default");
    expect(screen.getAllByText("Round window")).toHaveLength(1);
    expect(screen.getByLabelText("Round window")).toBeEnabled();
    expect(screen.getByLabelText("Event name")).toBeDisabled();
    expect(screen.getByLabelText("Maximum rounds (optional)")).toBeDisabled();
    expect(screen.queryByRole("list", { name: "Setup steps" })).toBeNull();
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
  // scenario: A starter pack is optional and has no type to choose
  it("states the file facts only and asks for no type or requirement (D-149)", async () => {
    await renderSetup("empty");
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    expect(screen.queryByLabelText("Starter pack type")).toBeNull();
    expect(
      screen.queryByRole("switch", { name: "A pack is required before Round 1 opens" }),
    ).toBeNull();
    // D-149: no pack-upload pointer in this block.
    expect(screen.queryByText(/starter pack is optional/i)).toBeNull();
    expect(screen.queryByText(/Upload one on Mission control/i)).toBeNull();
    expect(screen.getByText(/The app takes the default formats/)).toBeVisible();
    expect(screen.getByText(/The app removes hidden file data/)).toBeVisible();
    expect(screen.getByText(/People can send a file link instead of a file/)).toBeVisible();
  });

  it("previews the one pack message that participants receive", async () => {
    // D-117: one pack kind, so the engine builds one pack message.
    await renderSetup("empty", {
      query: "?step=review",
      edit: (data) => {
        data.packPreview = "Open the zip and load the template.";
      },
    });
    expect(screen.getByText("Preview the pack message")).toBeInTheDocument();
    expect(screen.getByText(/Open the zip and load the template/)).toBeInTheDocument();
    expect(screen.getByText(/Open the zip and load the template/).closest("pre")).toHaveClass(
      "preview-text",
    );
  });
});

describe("the derived shape line", () => {
  it("says how many tracks each person edits", async () => {
    await renderSetup("empty");
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Claim cap"), { target: { value: "3" } });
    expect(screen.getByText("Each person edits up to 3 tracks.")).toBeVisible();
  });
});
