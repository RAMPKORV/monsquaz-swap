import { openUrl } from "@tauri-apps/plugin-opener";
import packageInfo from "../package.json";

/** The opener capability allows exactly this prefix. */
const NEW_ISSUE_URL = "https://github.com/RAMPKORV/monsquaz-swap/issues/new";

/**
 * A new public issue, prefilled with the error code and the app version only.
 * Never add paths, names, tokens, or event data: the issue is public.
 */
export function reportProblemUrl(code?: string): string {
  const title = code ? `Problem: ${code}` : "Problem report";
  const body = [
    code ? `Error code: ${code}` : null,
    `App version: ${packageInfo.version}`,
    "",
    "What did you do before the problem?",
  ]
    .filter((line) => line !== null)
    .join("\n");
  const query = new URLSearchParams({ title, body });
  return `${NEW_ISSUE_URL}?${query.toString()}`;
}

/** Open the prefilled issue in the browser. */
export async function reportProblem(code?: string): Promise<void> {
  const url = reportProblemUrl(code);
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}
