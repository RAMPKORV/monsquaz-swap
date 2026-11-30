import { open as openDialog } from "@tauri-apps/plugin-dialog";

/**
 * Pick one file with the native dialog (MSW-201). Returns null when the host
 * cancels. The demo returns a placeholder path so the flow stays clickable.
 */
export async function pickFile(): Promise<string | null> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return "demo-edit.it";
  }
  const picked = await openDialog({ multiple: false, directory: false });
  if (!picked || Array.isArray(picked)) {
    return null;
  }
  return picked;
}
