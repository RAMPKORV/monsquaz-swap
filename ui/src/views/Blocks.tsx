// D-110: block a participant, block a person in advance, and unblock. The host
// copy says "Block" for both (R1 #10).
//
// One module holds the two dialogs and the Settings card, so the scope, the
// credit, and the note read the same in both dialogs. The engine blocks every
// account linked to the person; the dialogs say it once in the scope help.
import { useEffect, useState } from "react";
import type { BlockEntry, EventSummary, MemberOption, PeopleData, PersonRow } from "../types";
import { PersonPicker } from "../components/PersonPicker";
import { Button, Dialog, Field } from "../components";
import { formatDate } from "../format";
import { useTrackName } from "../trackNames";
import {
  blockPerson,
  initialScenario,
  listBlocks,
  loadPeople,
  unblockPerson,
} from "../data/client";

function errorText(error: unknown, fallback: string): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : fallback;
}

/** The People data of the current event. A forced demo state reads the default. */
function currentPeople(): Promise<PeopleData> {
  const scenario = initialScenario();
  return loadPeople(scenario === "loading" || scenario === "error" ? "default" : scenario);
}

/**
 * The account in a paste, so the dialog can tell whether the person is in the
 * event. The backend reads the paste again and owns the refusal.
 */
export function pastedAccount(text: string): string | null {
  const digits = /(\d{17,20})/.exec(text)?.[1];
  return digits ?? null;
}

/** The scope, the credit, and the note: the same three choices in both dialogs. */
function BlockChoices({
  eventName,
  everyEvent,
  onEveryEvent,
  hideCredit,
  onHideCredit,
  showCredit,
  note,
  onNote,
}: {
  eventName: string | null;
  everyEvent: boolean;
  onEveryEvent: (next: boolean) => void;
  /** Null until the host picks: the credit has no default (D-115). */
  hideCredit: boolean | null;
  onHideCredit: (next: boolean) => void;
  showCredit: boolean;
  note: string;
  onNote: (next: string) => void;
}) {
  return (
    <>
      <fieldset className="time-choice time-choice--spaced" aria-describedby="block-scope-help">
        <legend className="field-label">Block from</legend>
        <label className="time-choice__option">
          <input
            type="radio"
            data-field="block-scope"
            name="block-scope"
            checked={!everyEvent}
            disabled={eventName === null}
            onChange={() => onEveryEvent(false)}
          />
          <span>
            <strong>This event</strong>
            <span className="field-help">{eventName ?? "There is no event yet."}</span>
          </span>
        </label>
        <label className="time-choice__option">
          <input
            type="radio"
            data-field="block-scope"
            name="block-scope"
            checked={everyEvent}
            onChange={() => onEveryEvent(true)}
          />
          <span>
            <strong>Every event</strong>
            <span className="field-help">This event and every event you host later.</span>
          </span>
        </label>
        <p className="field-help" id="block-scope-help">
          Linked accounts are blocked too.
        </p>
      </fieldset>
      {showCredit ? (
        <fieldset className="time-choice time-choice--spaced">
          <legend className="field-label">Public credits</legend>
          <label className="time-choice__option">
            <input
              type="radio"
              data-field="block-credit"
              name="block-credit"
              checked={hideCredit === false}
              onChange={() => onHideCredit(false)}
            />
            <span>
              <strong>Keep their name in the credits</strong>
            </span>
          </label>
          <label className="time-choice__option">
            <input
              type="radio"
              data-field="block-credit"
              name="block-credit"
              checked={hideCredit === true}
              onChange={() => onHideCredit(true)}
            />
            <span>
              <strong>Show “Removed participant”</strong>
            </span>
          </label>
        </fieldset>
      ) : null}
      <Field
        label="Note (optional)"
        htmlFor="block-note"
        helpId="block-note-help"
        help="Only you see the note. The person never reads it."
      >
        <input
          id="block-note"
          data-field="block-note"
          className="input"
          type="text"
          value={note}
          aria-describedby="block-note-help"
          onChange={(event) => onNote(event.target.value)}
        />
      </Field>
    </>
  );
}

/** The block from the Participants row: the person is carried, the host picks the rest. */
export function BanDialog({
  row,
  eventName,
  stage,
  fillInFlow = "host_appoints",
  mode = "Classic",
  queueStopped = false,
  onClose,
  onBanned,
}: {
  row: PersonRow;
  eventName: string | null;
  /** R14: after the reveal the block changes no removal and no credits. */
  stage?: EventSummary["stage"];
  /** What happens to a held track: the one sentence the dialogs share. */
  fillInFlow?: "host_appoints" | "auto_chain" | "host_list";
  mode?: "Classic" | "Queue";
  /** D-126: a stopped queue sends no more offers. */
  queueStopped?: boolean;
  onClose: () => void;
  onBanned: (people: PeopleData) => void;
}) {
  const revealed = stage === "Reveal";
  const [everyEvent, setEveryEvent] = useState(false);
  // D-115: no default. The host picks the credit before the block can run.
  const [hideCredit, setHideCredit] = useState<boolean | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const track = useTrackName();
  const name = row.displayName;
  const held = row.holding ?? row.offer;
  const turn = held
    ? `Their turn on ${track.name(held.trackCode, held.roundNo)} is revoked. ${
        mode === "Queue"
          ? queueStopped
            ? "The queue is stopped, so the track stays out."
            : "The track goes back to the queue."
          : fillInFlow === "auto_chain"
            ? "The track goes on to its next person unchanged."
            : "The track becomes an empty spot until you choose a fill-in, or pass the track on unchanged."
      }`
    : "They hold no turn now, so no track changes.";
  const keeps =
    row.role === "Fill-in"
      ? "Their past edits stay in the album."
      : "Their seed and their edits stay in the album.";

  async function ban() {
    if (!revealed && hideCredit === null) {
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      await blockPerson({
        account: row.id,
        displayName: name,
        everyEvent,
        hideCredit: revealed ? false : hideCredit === true,
        note,
      });
      onBanned(await currentPeople());
    } catch (error) {
      setProblem(errorText(error, `${name} was not blocked. Try again.`));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title={`Block ${name}`}
      onClose={() => {
        if (!busy) {
          onClose();
        }
      }}
      closeDisabled={busy}
      busy={busy}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="danger"
            actionId="ban-participant"
            className="dialog__danger-action"
            onClick={() => void ban()}
            disabled={busy || (!revealed && hideCredit === null)}
            describedBy={!revealed && hideCredit === null ? "block-credit-needed" : undefined}
          >
            {busy ? "Blocking…" : `Block ${name}`}
          </Button>
        </>
      }
    >
      {revealed ? (
        <>
          <p className="block-dialog__lead">
            This blocks {name} from future joins. The event is revealed, so their name and credits
            stay in the album.
          </p>
          <ul className="dialog-list">
            <li>
              {everyEvent
                ? `${name} cannot join this event or any event you host later.`
                : `${name} cannot join this event again.`}
            </li>
            <li>You can unblock them in Settings.</li>
          </ul>
        </>
      ) : (
        <ul className="dialog-list">
          <li>
            {name} leaves the event now. {turn}
          </li>
          <li>{keeps}</li>
          <li>
            {everyEvent
              ? `${name} cannot join this event or any event you host later.`
              : `${name} cannot join this event again.`}
          </li>
          <li>
            {hideCredit === null
              ? "You choose what the public credits show."
              : hideCredit
                ? "The public credits show “Removed participant” in place of their name."
                : "The public credits keep their name."}
          </li>
          <li>The bot answers no more messages or files from them.</li>
          <li>You can unblock them in Settings. The removal stays.</li>
        </ul>
      )}
      <BlockChoices
        eventName={eventName}
        everyEvent={everyEvent}
        onEveryEvent={setEveryEvent}
        hideCredit={hideCredit}
        onHideCredit={setHideCredit}
        showCredit={!revealed}
        note={note}
        onNote={setNote}
      />
      {!revealed && hideCredit === null ? (
        <p className="field-help" id="block-credit-needed">
          Choose what the public credits show.
        </p>
      ) : null}
      {problem ? (
        <p className="field-help field-help--danger" role="alert">
          {problem}
        </p>
      ) : null}
    </Dialog>
  );
}

/** Block a person before they join: pick a member, or paste an account. */
export function BlockDialog({
  onClose,
  onBlocked,
}: {
  onClose: () => void;
  onBlocked: (entries: BlockEntry[]) => void;
}) {
  const [people, setPeople] = useState<PeopleData | null>(null);
  const [picked, setPicked] = useState<MemberOption | null>(null);
  // D-125: a block starts on this event, and the host can pick every event.
  const [everyEvent, setEveryEvent] = useState(false);
  // D-115: no default credit for a person in the event.
  const [hideCredit, setHideCredit] = useState<boolean | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    // Without People data the dialog still blocks for every event.
    currentPeople().then(setPeople, () => setPeople({ event: null, rows: [] }));
  }, []);
  const eventName = people?.event?.name ?? null;
  // R15: derive the stage from the loaded roster. After the reveal the engine
  // only writes the block, so the Settings dialog takes the same block-only
  // path as the Participants dialog.
  const revealed = people?.event?.stage === "Reveal";
  const target = picked?.id ?? null;
  const row = target ? (people?.rows.find((entry) => entry.id === target) ?? null) : null;
  const name = picked?.name ?? row?.displayName ?? null;
  const shownName = name ?? "This person";
  const inEvent = row !== null && row.status !== "Left" && row.status !== "Removed";
  const account = picked?.id ?? "";
  const refusal = busy
    ? "The block is being saved."
    : account === ""
      ? "Choose a member or paste an account first."
      : !revealed && row !== null && hideCredit === null
        ? "Choose what the public credits show."
        : null;

  async function block() {
    setBusy(true);
    setProblem(null);
    try {
      const list = await blockPerson({
        account,
        displayName: name ?? "",
        everyEvent: eventName === null ? true : everyEvent,
        hideCredit: revealed ? false : row !== null && hideCredit === true,
        note,
      });
      onBlocked(list.entries);
    } catch (error) {
      setProblem(errorText(error, "The block was not saved. Try again."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Block someone"
      onClose={() => {
        if (!busy) {
          onClose();
        }
      }}
      closeDisabled={busy}
      busy={busy}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="danger"
            actionId="block-person"
            className="dialog__danger-action"
            onClick={() => void block()}
            disabled={refusal !== null}
            describedBy={refusal ? "block-refusal" : undefined}
          >
            {busy ? "Blocking…" : name ? `Block ${name}` : "Block this account"}
          </Button>
        </>
      }
    >
      <p className="block-dialog__lead">
        {revealed
          ? `This blocks ${shownName} from future joins. The event is revealed, so the block changes no credits.`
          : "A blocked person cannot join. The bot tells them once and answers no more messages or files from them."}
      </p>
      <PersonPicker
        id="block-member"
        label="Person"
        value={picked?.id ?? ""}
        selected={picked}
        allowNonMember
        onChange={(person) => {
          setPicked(person);
          setProblem(null);
        }}
      />
      {problem ? (
        <p className="field-help field-help--danger" id="block-problem" role="alert">
          {problem}
        </p>
      ) : null}
      {revealed ? (
        <ul className="dialog-list">
          <li>
            {everyEvent
              ? `${shownName} cannot join this event or any event you host later.`
              : `${shownName} cannot join this event again.`}
          </li>
          <li>You can unblock them in Settings.</li>
        </ul>
      ) : inEvent ? (
        <ul className="dialog-list">
          <li>{shownName} is in this event. The block removes them now.</li>
          <li>Their open turn is revoked. Their seed and their edits stay in the album.</li>
        </ul>
      ) : null}
      <BlockChoices
        eventName={people === null ? "this event" : eventName}
        everyEvent={eventName === null ? true : everyEvent}
        onEveryEvent={setEveryEvent}
        hideCredit={hideCredit}
        onHideCredit={setHideCredit}
        showCredit={row !== null && !revealed}
        note={note}
        onNote={setNote}
      />
      {refusal && !busy ? (
        <p className="field-help" id="block-refusal">
          {refusal}
        </p>
      ) : null}
    </Dialog>
  );
}

/** The Settings card: every block, one Unblock per entry, and a way to add one. */
export function BlockedPeopleCard({
  timezone,
  onUnblocked,
}: {
  timezone?: string;
  /** D-127: refresh the roster, so a removed person's Restore is live. */
  onUnblocked?: () => void;
}) {
  const [entries, setEntries] = useState<BlockEntry[] | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [open, setOpen] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "block",
  );
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    listBlocks().then(
      (list) => live && setEntries(list.entries),
      (error: unknown) => live && setReadError(errorText(error, "The block list was not read.")),
    );
    return () => {
      live = false;
    };
  }, [readAttempt]);

  async function unblock(entry: BlockEntry) {
    const key = `${entry.userId}:${entry.eventId ?? ""}`;
    setBusy(key);
    setProblem(null);
    try {
      setEntries((await unblockPerson(entry.userId, entry.eventId)).entries);
      // D-127: the removed row still carries the old blocked flag until the
      // roster loads again, so the Restore action would stay out of reach.
      onUnblocked?.();
    } catch (error) {
      const shown = entry.displayName === entry.userId ? "A Discord account" : entry.displayName;
      setProblem(errorText(error, `${shown} was not unblocked. Try again.`));
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="card" aria-labelledby="blocks-title">
      <div className="card__header">
        <div>
          <h2 id="blocks-title">Blocked people</h2>
          <p className="card__subtitle">
            A blocked person cannot join. The bot answers no messages or files from them.
          </p>
        </div>
      </div>
      {entries === null ? (
        readError ? (
          <div>
            <p className="field-help field-help--danger" role="alert">
              {readError}
            </p>
            <Button
              variant="secondary"
              icon="refresh"
              onClick={() => {
                setReadError(null);
                setReadAttempt((count) => count + 1);
              }}
            >
              Retry
            </Button>
          </div>
        ) : (
          <p className="muted" role="status">
            Reading the block list…
          </p>
        )
      ) : entries.length === 0 ? (
        <p className="muted">No one is blocked.</p>
      ) : (
        <div className="channel-map" role="list" aria-label="Blocked people">
          {entries.map((entry) => {
            const key = `${entry.userId}:${entry.eventId ?? ""}`;
            const scope =
              entry.eventId === null ? "Every event" : (entry.eventName ?? "This event");
            return (
              <div className="channel-map__row" role="listitem" key={key}>
                <div>
                  <span className="field-label">
                    {entry.displayName === entry.userId ? "A Discord account" : entry.displayName}
                  </span>

                  <span className="field-help">
                    {scope} · blocked {formatDate(entry.createdAt, timezone)}
                  </span>
                  {entry.note ? <span className="field-help">Note: {entry.note}</span> : null}
                </div>
                <Button
                  variant="secondary"
                  actionId="unblock-person"
                  ariaLabel={`Unblock ${
                    entry.displayName === entry.userId ? "a Discord account" : entry.displayName
                  } (${scope})`}
                  onClick={() => void unblock(entry)}
                  disabled={busy !== null}
                >
                  {busy === key ? "Unblocking…" : "Unblock"}
                </Button>
              </div>
            );
          })}
        </div>
      )}
      {problem ? (
        <p className="field-help field-help--danger" role="alert">
          {problem}
        </p>
      ) : null}
      <Button variant="secondary" icon="lock" onClick={() => setOpen(true)}>
        Block someone…
      </Button>
      {open ? (
        <BlockDialog
          onClose={() => setOpen(false)}
          onBlocked={(next) => {
            setEntries(next);
            // The People rows cache the blocked flag and the turn.
            onUnblocked?.();
            setOpen(false);
          }}
        />
      ) : null}
    </section>
  );
}
