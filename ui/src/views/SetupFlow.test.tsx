import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { SetupView } from "./Setup";
import { demoSetup } from "../data/demo";
import type { EventDraft, SetupData } from "../types";

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

beforeEach(() => {
  window.sessionStorage.clear();
  setUrl("?step=0");
});

async function renderSetup(
  scenario: Parameters<typeof demoSetup>[0] = "empty",
  edit?: (data: SetupData) => void,
) {
  const data = await demoSetup(scenario);
  edit?.(data);
  const onCreate = vi.fn<(draft: EventDraft) => void | Promise<unknown>>();
  const onSave = vi.fn();
  render(
    <SetupView
      data={data}
      timezone="Europe/Stockholm"
      readiness={null}
      onAction={vi.fn()}
      onCreate={onCreate}
      onSave={onSave}
    />,
  );
  return { data, onCreate, onSave };
}

function openAdvanced() {
  fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
  // jsdom toggles the open attribute but does not dispatch the toggle event
  // that React listens to, so tell the component the same thing a browser does.
  const details = screen
    .getByText("Advanced", { selector: "summary" })
    .closest("details") as HTMLDetailsElement;
  fireEvent(details, new Event("toggle"));
}

function nameEvent(value = "Winter Swap") {
  fireEvent.change(screen.getByLabelText("Event name"), { target: { value } });
}

describe("the setup step change", () => {
  it("keeps Advanced open after Review and Back", async () => {
    await renderSetup();
    nameEvent();
    openAdvanced();
    const details = screen
      .getByText("Advanced", { selector: "summary" })
      .closest("details") as HTMLDetailsElement;
    expect(details.open).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Back" }));

    expect(
      (
        screen
          .getByText("Advanced", { selector: "summary" })
          .closest("details") as HTMLDetailsElement
      ).open,
    ).toBe(true);
  });

  it("scrolls the step heading into view when the step changes", async () => {
    const scroll = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scroll;
    try {
      await renderSetup();
      nameEvent();
      scroll.mockClear();
      fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
      await waitFor(() => expect(scroll).toHaveBeenCalled());
      expect(screen.getByRole("heading", { level: 2, name: "Review" })).toBeInTheDocument();
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });
});

describe("the setup create action", () => {
  it("creates with the number the host typed after clearing the field", async () => {
    const { onCreate } = await renderSetup();
    nameEvent();
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    openAdvanced();
    const claimWindow = screen.getByLabelText("Claim window");
    fireEvent.change(claimWindow, { target: { value: "" } });
    fireEvent.change(claimWindow, { target: { value: "16" } });

    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Create event" }));

    expect(onCreate).toHaveBeenCalledWith(expect.objectContaining({ claimWindowHours: 16 }));
  });

  it("ignores a second click while the first create is in flight", async () => {
    let resolveCreate: (() => void) | undefined;
    const { onCreate } = await renderSetup();
    onCreate.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          resolveCreate = resolve;
        }),
    );
    nameEvent();
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));

    const create = screen.getByRole("button", { name: "Create event" });
    fireEvent.click(create);
    fireEvent.click(create);

    expect(onCreate).toHaveBeenCalledTimes(1);
    expect(create).toBeDisabled();
    resolveCreate?.();
    await waitFor(() => expect(create).toBeEnabled());
  });

  it("keeps the form and the session draft when create fails", async () => {
    const { onCreate } = await renderSetup();
    onCreate.mockRejectedValue(new Error("Nothing changed."));
    nameEvent();
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));

    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    await waitFor(() => expect(onCreate).toHaveBeenCalledTimes(1));

    expect(await screen.findByRole("heading", { level: 2, name: "Review" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create event" })).toBeEnabled();
    const stored = window.sessionStorage.getItem("msw.setup.draft.new");
    expect(stored).toContain("Winter Swap");
  });

  it("removes the session draft only after the create call resolves and the page closes", async () => {
    setUrl("?step=0");
    const data = await demoSetup("empty");
    function Harness() {
      const [open, setOpen] = useState(true);
      return open ? (
        <SetupView
          data={data}
          timezone="Europe/Stockholm"
          readiness={null}
          onAction={vi.fn()}
          onCreate={() => {
            setOpen(false);
          }}
          onSave={vi.fn()}
        />
      ) : (
        <span>Created</span>
      );
    }
    render(<Harness />);
    nameEvent();
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    expect(window.sessionStorage.getItem("msw.setup.draft.new")).toContain("Winter Swap");

    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(await screen.findByText("Created")).toBeInTheDocument();
    await waitFor(() => expect(window.sessionStorage.getItem("msw.setup.draft.new")).toBeNull());
  });
});

describe("the review details", () => {
  it("renders no empty warnings wrapper", async () => {
    setUrl("?step=review");
    const data = await demoSetup("empty");
    data.warnings = [];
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
    expect(document.querySelector(".warnings")).toBeNull();
  });

  it("renders the warnings wrapper when a warning exists", async () => {
    setUrl("?step=review");
    const data = await demoSetup("empty");
    data.warnings = [{ id: "w1", tone: "warn", title: "A warning", detail: "Something to check." }];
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
    expect(document.querySelector(".warnings")).not.toBeNull();
  });

  it("shows the starter pack upload only while the event is a draft", async () => {
    setUrl("?step=review");
    const joined = await demoSetup("join-seeded");
    const view = render(
      <SetupView
        data={joined}
        timezone="Europe/Stockholm"
        readiness={null}
        onAction={vi.fn()}
        onCreate={vi.fn()}
        onSave={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: "Upload the starter pack" })).toBeNull();
    view.unmount();
  });

  it("keeps No reminder across Queue, Rounds, and Queue", async () => {
    await renderSetup("seed-setup");
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    expect(screen.getByLabelText("Claim reminder")).toHaveValue("6");

    fireEvent.change(screen.getByLabelText("Claim reminder"), { target: { value: "none" } });
    fireEvent.click(screen.getByRole("radio", { name: /^Rounds/ }));
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));

    expect(screen.getByLabelText("Claim reminder")).toHaveValue("none");
  });
});
