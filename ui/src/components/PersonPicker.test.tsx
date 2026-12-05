import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { PersonPicker } from "./PersonPicker";
import { resolveBotMember, searchBotMembers } from "../data/client";
import type { MemberOption } from "../types";

vi.mock("../data/client", async (original) => ({
  ...(await original<typeof import("../data/client")>()),
  searchBotMembers: vi.fn(),
  resolveBotMember: vi.fn(),
}));

const mira = {
  id: "77",
  name: "Mira",
  username: "mira",
  bot: false,
  pending: false,
};

describe("PersonPicker", () => {
  // scenario: The host searches the server for a person
  it("searches the server and chooses a person", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [mira], truncated: false });
    const onChange = vi.fn();
    render(
      <PersonPicker id="person" label="Person" value="" selected={null} onChange={onChange} />,
    );
    const input = screen.getByRole("combobox", { name: "Person" });
    fireEvent.change(input, { target: { value: "Mi" } });
    const option = await screen.findByRole("option", { name: /Mira/ });
    fireEvent.click(option);
    expect(onChange).toHaveBeenCalledWith(mira);
  });

  it("closes the list on Escape without choosing", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [mira], truncated: false });
    const onChange = vi.fn();
    render(
      <PersonPicker id="person" label="Person" value="" selected={null} onChange={onChange} />,
    );
    const input = screen.getByRole("combobox", { name: "Person" });
    fireEvent.change(input, { target: { value: "Mi" } });
    await screen.findByRole("option", { name: /Mira/ });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });

  it("keeps a duplicate person visible and disabled with the reason", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [mira], truncated: false });
    render(
      <PersonPicker
        id="person"
        label="Person"
        value=""
        selected={null}
        onChange={() => undefined}
        exclude={new Map([["77", "Already in this event."]])}
      />,
    );
    fireEvent.change(screen.getByRole("combobox", { name: "Person" }), {
      target: { value: "Mi" },
    });
    const option = await screen.findByRole("option", { name: /Mira/ });
    expect(option).toBeDisabled();
    expect(option).toHaveTextContent("Already in this event.");
  });

  // scenario: A pasted account is not in the server
  it("refuses a pasted account outside the server", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [], truncated: false });
    vi.mocked(resolveBotMember).mockResolvedValue({ person: mira, isMember: false });
    render(
      <PersonPicker
        id="person"
        label="Person"
        value=""
        selected={null}
        onChange={() => undefined}
      />,
    );
    fireEvent.click(screen.getByText("Paste a user id, mention, or profile link"));
    fireEvent.change(screen.getByLabelText("User id, mention, or profile link"), {
      target: { value: "77" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check account" }));
    expect(await screen.findByText(/This person is not in the server/)).toBeInTheDocument();
  });

  it("drops old results as soon as the query changes", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [mira], truncated: false });
    render(
      <PersonPicker
        id="person"
        label="Person"
        value=""
        selected={null}
        onChange={() => undefined}
      />,
    );
    const input = screen.getByRole("combobox", { name: "Person" });
    fireEvent.change(input, { target: { value: "Mi" } });
    const option = await screen.findByRole("option", { name: /Mira/ });
    expect(option).toBeInTheDocument();

    fireEvent.change(input, { target: { value: "Ry" } });
    expect(screen.queryByRole("option", { name: /Mira/ })).toBeNull();
  });

  it("focuses the Change button after the host chooses a person", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({ members: [mira], truncated: false });
    function Harness() {
      const [picked, setPicked] = useState<MemberOption | null>(null);
      return (
        <PersonPicker
          id="person"
          label="Person"
          value={picked?.id ?? ""}
          selected={picked}
          onChange={setPicked}
        />
      );
    }
    render(<Harness />);
    fireEvent.change(screen.getByRole("combobox", { name: "Person" }), {
      target: { value: "Mi" },
    });
    fireEvent.click(await screen.findByRole("option", { name: /Mira/ }));

    await waitFor(() => expect(screen.getByRole("button", { name: "Change" })).toHaveFocus());
  });
});
