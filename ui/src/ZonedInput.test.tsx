import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { ZonedDateTimeInput } from "./components";

function Harness({ initial, adjustHours }: { initial: string; adjustHours?: number[] }) {
  const [value, setValue] = useState(initial);
  return (
    <ZonedDateTimeInput
      id="when"
      ariaLabel="When"
      zone="Europe/Stockholm"
      value={value}
      onChange={setValue}
      adjustHours={adjustHours}
    />
  );
}

describe("ZonedDateTimeInput", () => {
  // scenario: The host types a date and time in the event time zone
  it("names the event zone next to the field and reads typed text", () => {
    render(<Harness initial="27 Nov 2026 · 19:35" />);
    const field = screen.getByLabelText("When");
    expect(field).toHaveAttribute("type", "text");
    expect(screen.getByText("Europe/Stockholm")).toBeInTheDocument();
    expect(field.getAttribute("aria-describedby")).toContain("when-zone");
    fireEvent.change(field, { target: { value: "28 Nov 2026 08:00" } });
    fireEvent.blur(field);
    expect(field).toHaveValue("28 Nov 2026 08:00");
    expect(field).not.toHaveAttribute("aria-invalid");
  });

  it("says how to type a date only after the host leaves the field", () => {
    render(<Harness initial="27 Nov 2026 · 19:35" />);
    const field = screen.getByLabelText("When");
    fireEvent.change(field, { target: { value: "11/28/2026 8:00 PM" } });
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.blur(field);
    const error = screen.getByRole("alert");
    expect(error).toHaveTextContent("Type the date and time like 27 Nov 2026 19:35.");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(field.getAttribute("aria-describedby")).toContain(error.id);
  });

  it("adds hours from a chip and keeps the one text format", () => {
    render(<Harness initial="27 Nov 2026 · 19:35" adjustHours={[1, 6, 12]} />);
    fireEvent.click(screen.getByRole("button", { name: "+1 h" }));
    expect(screen.getByLabelText("When")).toHaveValue("27 Nov 2026 · 20:35");
    fireEvent.click(screen.getByRole("button", { name: "+12 h" }));
    expect(screen.getByLabelText("When")).toHaveValue("28 Nov 2026 · 08:35");
  });

  it("shows no chip while the value cannot be read", () => {
    render(<Harness initial="not a date" adjustHours={[1]} />);
    expect(screen.queryByRole("button", { name: "+1 h" })).toBeNull();
  });

  it("refuses a time the spring clock change skips", () => {
    render(<Harness initial="29 Mar 2026 02:30" />);
    fireEvent.blur(screen.getByLabelText("When"));
    expect(screen.getByRole("alert")).toHaveTextContent(
      "29 Mar 2026 02:30 does not exist in Europe/Stockholm: the clocks move forward.",
    );
  });
});
