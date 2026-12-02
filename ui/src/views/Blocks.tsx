// D-110: ban a participant, block a person in advance, and unblock.
//
// One module holds the two dialogs and the Settings card, so the scope, the
// credit, and the note read the same in both dialogs. The engine blocks every
// account linked to the person; the dialogs say it once in the scope help.
import { useEffect, useState } from "react";
import type { BlockEntry, MemberOption, PeopleData, PersonRow } from "../types";
import { Button, Dialog, Field } from "../components";
import { formatDate } from "../format";
import {
  blockPerson,
  initialScenario,
  listBlocks,
  loadBotMembers,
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
  hideCredit: boolean;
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
              checked={!hideCredit}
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
              checked={hideCredit}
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

/** The ban from the Participants row: the person is carried, the host picks the rest. */
export function BanDialog({
  row,
  eventName,
  fillInFlow = "host_appoints",
  mode = "Classic",
  onClose,
  onBanned,
}: {
  row: PersonRow;
  eventName: string | null;
  /** What happens to a held track: the one sentence the dialogs share. */
  fillInFlow?: "host_appoints" | "auto_chain" | "host_list";
  mode?: "Classic" | "Async";
  onClose: () => void;
  onBanned: (people: PeopleData) => void;
}) {
  const [everyEvent, setEveryEvent] = useState(false);
  const [hideCredit, setHideCredit] = useState(false);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const name = row.displayName;
  const turn = row.holding
    ? `Their turn on track ${row.holding.trackCode} in round ${row.holding.roundNo} is revoked. ${
        mode === "Async"
          ? "The track goes back to the queue."
          : fillInFlow === "auto_chain"
            ? "The track goes on to its next person unchanged."
            : "The track becomes an empty spot until you choose a fill-in or pass it."
      }`
    : "They hold no turn now, so no track changes.";
  const keeps =
    row.role === "Fill-in"
      ? "Their past edits stay in the album."
      : "Their seed and their edits stay in the album.";

  async function ban() {
    setBusy(true);
    setProblem(null);
    try {
      await blockPerson({
        account: row.id,
        displayName: name,
        everyEvent,
        hideCredit,
        note,
      });
      onBanned(await currentPeople());
    } catch (error) {
      setProblem(errorText(error, `${name} was not banned. Try again.`));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title={`Ban ${name}`}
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
            disabled={busy}
          >
            {busy ? "Banning…" : `Ban ${name}`}
          </Button>
        </>
      }
    >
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
          {hideCredit
            ? "The public credits show “Removed participant” in place of their name."
            : "The public credits keep their name."}
        </li>
        <li>The bot answers no more messages or files from them.</li>
        <li>You can unblock them in Settings. The removal stays.</li>
      </ul>
      <BlockChoices
        eventName={eventName}
        everyEvent={everyEvent}
        onEveryEvent={setEveryEvent}
        hideCredit={hideCredit}
        onHideCredit={setHideCredit}
        showCredit
        note={note}
        onNote={setNote}
      />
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
  const [members, setMembers] = useState<MemberOption[] | null>(null);
  const [membersError, setMembersError] = useState<string | null>(null);
  const [memberId, setMemberId] = useState("");
  const [paste, setPaste] = useState(
    () => new URLSearchParams(window.location.search).get("paste") ?? "",
  );
  const [everyEvent, setEveryEvent] = useState(true);
  const [hideCredit, setHideCredit] = useState(false);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  async function readMembers() {
    setMembersError(null);
    try {
      setMembers(await loadBotMembers());
    } catch (error) {
      setMembers([]);
      setMembersError(errorText(error, "The server members were not read. Try again."));
    }
  }

  useEffect(() => {
    loadBotMembers().then(setMembers, (error: unknown) => {
      setMembers([]);
      setMembersError(errorText(error, "The server members were not read. Try again."));
    });
    // Without People data the dialog still blocks for every event.
    currentPeople().then(setPeople, () => setPeople({ event: null, rows: [] }));
  }, []);

  const eventName = people?.event?.name ?? null;
  const member = members?.find((entry) => entry.id === memberId) ?? null;
  const target = member?.id ?? pastedAccount(paste);
  const row = target ? (people?.rows.find((entry) => entry.id === target) ?? null) : null;
  const name = member?.name ?? row?.displayName ?? null;
  const shownName = name ?? "This person";
  const inEvent = row !== null && row.status !== "Left" && row.status !== "Removed";
  const account = member?.id ?? paste.trim();
  const refusal = busy
    ? "The block is being saved."
    : account === ""
      ? "Choose a member or paste an account first."
      : null;

  async function block() {
    setBusy(true);
    setProblem(null);
    try {
      const list = await blockPerson({
        account,
        displayName: name ?? "",
        everyEvent: eventName === null ? true : everyEvent,
        hideCredit: row !== null && hideCredit,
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
      <p>
        A blocked person cannot join. The bot tells them once and answers no more messages or files
        from them.
      </p>
      {membersError ? (
        <p className="field-help field-help--danger" role="alert">
          {membersError}{" "}
          <Button variant="quiet" onClick={() => void readMembers()}>
            Try again
          </Button>
        </p>
      ) : null}
      <Field
        label="Server member"
        htmlFor="block-member"
        helpId="block-member-help"
        help={
          members === null
            ? "Reading the server members…"
            : "Choose a name, or paste an account below."
        }
      >
        <select
          id="block-member"
          data-field="block-member"
          className="input"
          value={memberId}
          disabled={members === null || members.length === 0}
          aria-describedby="block-member-help"
          onChange={(event) => {
            setMemberId(event.target.value);
            setPaste("");
            setProblem(null);
          }}
        >
          <option value="">Choose a member</option>
          {(members ?? []).map((entry) => (
            <option key={entry.id} value={entry.id}>
              {entry.name}
            </option>
          ))}
        </select>
      </Field>
      <Field
        label="Or paste an account"
        htmlFor="block-account"
        helpId="block-account-help"
        help="For a person who is not in the server: a Discord user ID, a mention, or a profile link."
      >
        <input
          id="block-account"
          data-field="block-account"
          className="input"
          type="text"
          value={paste}
          placeholder="https://discord.com/users/…"
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? "block-account-help block-problem" : "block-account-help"}
          onChange={(event) => {
            setPaste(event.target.value);
            setMemberId("");
            setProblem(null);
          }}
        />
      </Field>
      {problem ? (
        <p className="field-help field-help--danger" id="block-problem" role="alert">
          {problem}
        </p>
      ) : null}
      {inEvent ? (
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
        showCredit={row !== null}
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
export function BlockedPeopleCard({ timezone }: { timezone?: string }) {
  const [entries, setEntries] = useState<BlockEntry[] | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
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
  }, []);

  async function unblock(entry: BlockEntry) {
    const key = `${entry.userId}:${entry.eventId ?? ""}`;
    setBusy(key);
    setProblem(null);
    try {
      setEntries((await unblockPerson(entry.userId, entry.eventId)).entries);
    } catch (error) {
      setProblem(errorText(error, `${entry.displayName} was not unblocked. Try again.`));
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
        <p className="muted" role="status">
          {readError ?? "Reading the block list…"}
        </p>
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
                  {entry.displayName === entry.userId ? (
                    <span className="field-help">User ID {entry.userId}</span>
                  ) : null}
                  <span className="field-help">
                    {scope} · blocked {formatDate(entry.createdAt, timezone)}
                  </span>
                  {entry.note ? <span className="field-help">Note: {entry.note}</span> : null}
                </div>
                <Button
                  variant="secondary"
                  actionId="unblock-person"
                  ariaLabel={`Unblock ${entry.displayName} (${scope})`}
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
            setOpen(false);
          }}
        />
      ) : null}
    </section>
  );
}
