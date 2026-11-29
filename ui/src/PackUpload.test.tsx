import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import App from "./App";
import { uploadPack } from "./data/client";

vi.mock("./data/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./data/client")>()),
  uploadPack: vi.fn(),
}));

beforeEach(() => {
  window.sessionStorage.clear();
  window.history.pushState({}, "", "/?demo=1&state=seed-setup&view=mission");
});

// The host app rejects with a plain string, as a Tauri command does.
async function refuse(message: string) {
  vi.mocked(uploadPack).mockReset().mockRejectedValue(message);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Upload the starter pack…" }),
  );
  // The app has an always-present alert region, so wait for the banner text.
  const title = await screen.findByText(
    /The starter pack could not be uploaded/,
  );
  return title.closest('[role="alert"]') as HTMLElement;
}

describe("a refused starter pack", () => {
  // Message display for the scenario "A starter pack without a module file is refused".
  it("tells the host to add one module file", async () => {
    const alert = await refuse(
      "The starter pack has no module file. Add one module file as the template: .it, .xm.",
    );
    expect(alert).toHaveTextContent("The starter pack could not be uploaded.");
    expect(alert).toHaveTextContent("Add one module file as the template");
  });

  // Message display for the scenario "A starter pack with templates in two formats is refused".
  it("names both formats and tells the host to keep one", async () => {
    const alert = await refuse(
      "The starter pack has templates in more than one format: .it and .xm. Keep one format and remove the other templates.",
    );
    expect(alert).toHaveTextContent(".it and .xm");
    expect(alert).toHaveTextContent("Keep one format");
  });

  // Message display for the scenario "A broken template is refused".
  it("tells the host to export the template again", async () => {
    const alert = await refuse(
      "The template file has no module data. Export the template again from your tracker.",
    );
    expect(alert).toHaveTextContent(
      "Export the template again from your tracker.",
    );
  });
});
