import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  exportKeepsakes,
  exportRunbook,
  linkAccounts,
  loadExportReadiness,
  removeParticipant,
  unlinkAccounts,
} from "./client";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (value: string) => value,
}));

// MSW-116, MSW-125, MSW-126: each new host control reaches its audited
// command with the target it already knows. No control types an id.
describe("new host commands", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValue({});
  });

  it("removes a participant with the reason the host picked", async () => {
    await removeParticipant("100", "inactive");
    expect(invoke).toHaveBeenCalledWith("host_remove_participant", {
      userId: "100",
      reason: "inactive",
    });
  });

  it("links and unlinks the two roster accounts", async () => {
    await linkAccounts("100", "200");
    expect(invoke).toHaveBeenCalledWith("host_link_accounts", {
      participantId: "100",
      linkedId: "200",
    });
    await unlinkAccounts("100");
    expect(invoke).toHaveBeenCalledWith("host_unlink_accounts", {
      userId: "100",
    });
  });

  it("reads the export blockers", async () => {
    await loadExportReadiness();
    expect(invoke).toHaveBeenCalledWith("host_export_readiness");
  });

  it("writes the runbook and the keepsakes to the chosen path", async () => {
    await exportRunbook("/host/runbook.zip");
    expect(invoke).toHaveBeenCalledWith("host_export_runbook", {
      path: "/host/runbook.zip",
    });
    await exportKeepsakes("/host/keepsakes.zip");
    expect(invoke).toHaveBeenCalledWith("host_export_keepsakes", {
      path: "/host/keepsakes.zip",
    });
  });
});
