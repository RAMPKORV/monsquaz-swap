import { Toggle } from "./components";

/**
 * The setup toggle for the living status post (MSW-196).
 *
 * The coordinator wires this into the setup form: add `statusPost: boolean`
 * to `EventDraft`, send it to `host_update_event`, and render
 *
 *   <StatusPostToggle
 *     checked={draft.statusPost}
 *     onChange={(statusPost) => update("statusPost", statusPost)}
 *   />
 *
 * in the setup review step. The default is on.
 */
export function StatusPostToggle({
  checked,
  onChange,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <Toggle
      checked={checked}
      onChange={onChange}
      label="Keep a status post in the announcement channel"
      description="On by default. The bot edits one message with the event name, the phase, the counts, and the next deadline. It never names a person or a track."
    />
  );
}
