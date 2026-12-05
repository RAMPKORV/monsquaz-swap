import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { SetupView } from "./Setup";
import { demoSetup } from "../data/demo";
import type { SetupData } from "../types";

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

beforeEach(() => {
  window.sessionStorage.clear();
  setUrl("?step=0");
});

async function renderSetup(edit?: (data: SetupData) => void) {
  const data = await demoSetup("empty");
  edit?.(data);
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

function openAdvanced() {
  fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
}

function numberField(label: string) {
  return screen.getByLabelText(label) as HTMLInputElement;
}

function clearThenType(label: string, text: string) {
  const field = numberField(label);
  fireEvent.change(field, { target: { value: "" } });
  expect(field).toHaveValue(null);
  fireEvent.change(field, { target: { value: text } });
  return field;
}

describe("numeric setup fields keep raw text", () => {
  // TODO(scenario): map "The host can clear a number field and type a new value" after approval.
  it("does not keep the old digits when the host clears the maximum rounds", async () => {
    await renderSetup();
    openAdvanced();

    const rounds = clearThenType("Maximum rounds (optional)", "6");
    expect(rounds).toHaveValue(6);
    expect(document.getElementById("rounds-error")).toBeNull();
  });

  it("does not keep the old digits in the auto-skip field", async () => {
    await renderSetup();
    openAdvanced();
    fireEvent.click(screen.getByRole("switch", { name: /Skip a missed turn by itself/ }));

    const grace = clearThenType("Skip a missed turn after", "6");
    expect(grace).toHaveValue(6);
  });

  it("does not keep the old digits in the queue windows and claim cap", async () => {
    await renderSetup();
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    openAdvanced();

    expect(clearThenType("Claim window", "8")).toHaveValue(8);
    expect(clearThenType("Edit window", "36")).toHaveValue(36);
    expect(clearThenType("Claim cap", "4")).toHaveValue(4);
  });

  it("does not keep the old digits in the fill-in windows", async () => {
    await renderSetup();
    openAdvanced();
    fireEvent.change(screen.getByLabelText("Fill-in flow"), { target: { value: "host_list" } });

    expect(clearThenType("Fill-in claim window", "4")).toHaveValue(4);
    expect(clearThenType("Fill-in edit window", "12")).toHaveValue(12);
  });

  it("does not keep the old digits in the group fields", async () => {
    await renderSetup();
    openAdvanced();
    fireEvent.change(screen.getByLabelText("Group suggestion"), { target: { value: "Manual" } });

    expect(clearThenType("Groups", "3")).toHaveValue(3);
    expect(clearThenType("People per group", "9")).toHaveValue(9);
  });

  it("does not keep the old digits in the final round and custom reminder", async () => {
    await renderSetup();
    openAdvanced();
    expect(clearThenType("Final round length", "36")).toHaveValue(36);

    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    fireEvent.change(screen.getByLabelText("Claim reminder"), { target: { value: "custom" } });
    expect(clearThenType("Custom claim reminder hours", "9")).toHaveValue(9);
  });

  it("clamps an out-of-range value only when the field loses focus", async () => {
    await renderSetup();
    openAdvanced();
    const rounds = numberField("Maximum rounds (optional)");

    fireEvent.change(rounds, { target: { value: "999" } });
    expect(rounds).toHaveValue(999);
    expect(screen.getAllByText("Enter 2 to 21 rounds, or leave the field empty.")[0]).toBeVisible();

    fireEvent.blur(rounds);
    expect(rounds).toHaveValue(21);
    expect(screen.queryByText("Enter 2 to 21 rounds, or leave the field empty.")).toBeNull();
  });

  it("never rewrites a typed value under the cursor", async () => {
    await renderSetup();
    openAdvanced();
    const rounds = numberField("Maximum rounds (optional)");

    fireEvent.focus(rounds);
    fireEvent.change(rounds, { target: { value: "1" } });
    fireEvent.change(rounds, { target: { value: "10" } });
    expect(rounds).toHaveValue(10);
    fireEvent.change(rounds, { target: { value: "100" } });
    expect(rounds).toHaveValue(100);
  });
});
