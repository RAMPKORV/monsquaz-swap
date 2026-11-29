// Diagnostic logging is opt-in (MONSQUAZ_LOG=1 in the app's environment).
// When it is on, a webview failure that never reaches the Rust side still
// lands in the app log. When it is off nothing is sent and no hook is added.
import { invoke } from "@tauri-apps/api/core";

export async function installDiagnostics(): Promise<void> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return;
  }
  const enabled = await invoke<boolean>("log_enabled").catch(() => false);
  if (!enabled) {
    return;
  }
  const send = (level: string, message: string) => {
    void invoke("ui_log", { level, message: String(message) }).catch(() => undefined);
  };
  window.addEventListener("error", (event) => {
    send("error", `${event.message} at ${event.filename}:${event.lineno}`);
  });
  window.addEventListener("unhandledrejection", (event) => {
    send("error", `unhandled rejection: ${String(event.reason)}`);
  });
  send("info", `webview ready ${navigator.userAgent}`);
}
