import { useEffect, useMemo, useRef, useState } from "react";
import { countOf } from "./i18n";
import type { EventSummary, FillInCandidate, FillInIneligible, FillInReview } from "./types";
import { Button, Dialog, ZonedDateTimeInput } from "./components";
import { formatInstant, formatZonedField, nowSecs, zonedEpoch } from "./format";
import { Icon } from "./icons";
import { useTrackName, type TrackNames } from "./trackNames";

/**
 * The one target summary for a fill-in. The caller carries the cell context,
 * so the dialog never asks for a track code or a round number.
 */
export type FillInTarget = {
  trackCode: string;
  roundNo: number;
  holderName?: string | null;
  holderState?: string | null;
  /** The round deadline in UTC seconds, when the round is open. */
  deadlineAt?: number | null;
};

type FillInLauncherProps = {
  target: FillInTarget;
  flow: NonNullable<EventSummary["fillInFlow"]>;
  timezone?: string;
  /** The fill-in edit window. A default due time is the later of the round
   * deadline and this window from now, which matches the engine. */
  editWindowHours: number;
  /** The claim window for an offer. */
  claimWindowHours: number;
  onLoadReview: (trackCode: string, roundNo: number) => Promise<FillInReview>;
  onOffer: (participantId: string, dueAt?: number) => Promise<void>;
  onStartList: (participantIds: string[]) => Promise<void>;
  onClose: () => void;
  onPassUnchanged: () => Promise<void>;
};

// R3 #12: plain words for the two fill-in groups (D-050).
const tierLabel = (tier: FillInCandidate["tier"]) =>
  tier === "volunteer" ? "Joined to fill in" : "Participant · extra turn";

/** A candidate's on-screen label. Hide names never prints a real name. */
function personLabel(names: TrackNames, name: string, index?: number, total?: number): string {
  if (!names.hidden) {
    return name;
  }
  return index === undefined || total === undefined || total <= 1
    ? "A person"
    : `Person ${index + 1}`;
}

/** Read-only subject. Round, track, holder or state, and the round deadline. */
export function TargetSummary({ target, timezone }: { target: FillInTarget; timezone?: string }) {
  const track = useTrackName();
  const queue = track.names.mode === "Queue";
  const holder = track.mask(
    target.holderName
      ? target.holderState
        ? `${target.holderName} · ${target.holderState}`
        : target.holderName
      : (target.holderState ?? "No one is editing this track"),
  );
  return (
    <dl className="target-summary" aria-label="Fill-in target" data-flow-step="review-target">
      <div>
        <dt>{queue ? "Step" : "Round"}</dt>
        <dd>{queue ? Math.max(1, target.roundNo - 1) : target.roundNo}</dd>
      </div>
      <div>
        <dt>Track</dt>
        <dd>{track.Name(target.trackCode)}</dd>
      </div>
      <div>
        <dt>Person editing</dt>
        <dd>{holder}</dd>
      </div>
      <div>
        <dt>{queue ? "Turn deadline" : "Round deadline"}</dt>
        <dd>{target.deadlineAt ? formatInstant(target.deadlineAt, timezone) : "Not scheduled"}</dd>
      </div>
    </dl>
  );
}

function PersonStats({ person }: { person: Pick<FillInCandidate, "seen" | "cap" | "edits"> }) {
  return (
    <span className="eligible-person__stats">
      Has edited {countOf(person.edits, "track")} · edits up to {countOf(person.cap, "track")}
    </span>
  );
}

function CandidateRow({
  candidate,
  selected,
  disabled,
  disabledReason,
  index,
  total,
  onSelect,
}: {
  candidate: FillInCandidate;
  selected?: boolean;
  disabled?: boolean;
  disabledReason?: string;
  index: number;
  total: number;
  onSelect: () => void;
}) {
  const track = useTrackName();
  return (
    <button
      type="button"
      className={`eligible-person${selected ? " eligible-person--selected" : ""}`}
      aria-pressed={selected}
      disabled={disabled}
      onClick={onSelect}
    >
      <span className="eligible-person__name">
        <span className="eligible-person__title">
          {selected ? (
            <span className="eligible-person__selected-mark">
              <Icon name="check" size={14} />
              <span className="visually-hidden">Selected </span>
            </span>
          ) : null}
          {personLabel(track.names, candidate.displayName, index, total)}
        </span>
        <span className="eligible-person__tier">
          {tierLabel(candidate.tier)}
          {/* D-123: Step in ranks the person higher for fill-ins. */}
          {candidate.stepIn ? " · Will step in" : ""}
        </span>
      </span>
      <PersonStats person={candidate} />
      {disabled && disabledReason ? (
        <span className="eligible-person__reason">{disabledReason}</span>
      ) : null}
    </button>
  );
}

function CandidateSummary({ candidate }: { candidate: FillInCandidate }) {
  const track = useTrackName();
  return (
    <div className="eligible-person eligible-person--selected">
      <span className="eligible-person__name">
        <span>{personLabel(track.names, candidate.displayName)}</span>
        <span className="eligible-person__tier">
          {tierLabel(candidate.tier)}
          {/* D-123: Step in ranks the person higher for fill-ins. */}
          {candidate.stepIn ? " · Will step in" : ""}
        </span>
      </span>
      <PersonStats person={candidate} />
    </div>
  );
}

const reasonCopy: Record<string, string> = {
  "the person is not active": "Not active in this event",
  "the person is not ready": "Paused or not ready",
  "the person already holds a track": "Already editing a track this round",
  "the person owns the track": "Owns this track",
  "the person has seen the track": "Has already worked on this track",
  "the person's offer for this track expired": "Their offer for this track expired",
  "the person reached the claim cap": "Already edits every track they picked",
  "the person did not submit their own turn in this round":
    "Has not submitted their own turn this round",
  "the person already took a fill-in turn in this round": "Already took a fill-in turn this round",
  "the plan gives the person this track": "The plan already gives them this track",
};

function hostReason(reason: string): string {
  return reasonCopy[reason] ?? reason;
}

function IneligibleList({ people, open }: { people: FillInIneligible[]; open: boolean }) {
  const track = useTrackName();
  if (people.length === 0) {
    return null;
  }
  return (
    <details className="eligible-ineligible" open={open}>
      <summary>
        <Icon name="chevron-down" size={16} />
        {countOf(people.length, "person", "people")} cannot take it now
      </summary>
      <ul role="list">
        {people.map((person, index) => (
          <li key={person.participantId}>
            <span className="eligible-person__name">
              {personLabel(track.names, person.displayName, index, people.length)}
            </span>
            <PersonStats person={person} />
            <span className="eligible-person__reason">{hostReason(person.reason)}.</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

/** The eligible list for single choice or for an ordered host list. */
export function EligiblePersonPicker({
  mode,
  candidates,
  selectedId,
  ordered,
  query,
  onQueryChange,
  onSelect,
  onAdd,
  onMove,
  onRemove,
}: {
  mode: "single" | "ordered";
  candidates: FillInCandidate[];
  selectedId?: string;
  ordered: string[];
  query: string;
  onQueryChange: (value: string) => void;
  onSelect: (participantId: string) => void;
  onAdd: (participantId: string) => void;
  onMove: (index: number, change: -1 | 1) => void;
  onRemove: (participantId: string) => void;
}) {
  const track = useTrackName();
  const hasVolunteer = candidates.some((candidate) => candidate.tier === "volunteer");
  const needle = query.trim().toLowerCase();
  // In list mode a person already in the list leaves the candidates: the
  // list above shows them, with Remove.
  const visible = candidates.filter(
    (candidate) =>
      candidate.displayName.toLowerCase().includes(needle) &&
      !(mode === "ordered" && ordered.includes(candidate.participantId)),
  );
  const byId = useMemo(
    () => new Map(candidates.map((candidate) => [candidate.participantId, candidate])),
    [candidates],
  );
  const [status, setStatus] = useState("");

  function move(index: number, change: -1 | 1, person: FillInCandidate) {
    if (index + change < 0 || index + change >= ordered.length) {
      return;
    }
    onMove(index, change);
    const position = change === -1 ? index : index + 2;
    setStatus(
      `${personLabel(track.names, person.displayName, index, ordered.length)} moved to position ${position} of ${ordered.length}.`,
    );
    requestAnimationFrame(() => {
      document
        .getElementById(`fill-in-${change === -1 ? "up" : "down"}-${person.participantId}`)
        ?.focus();
    });
  }

  function remove(person: FillInCandidate) {
    const index = ordered.indexOf(person.participantId);
    const next = ordered[index + 1] ?? ordered[index - 1];
    onRemove(person.participantId);
    setStatus(
      `${personLabel(track.names, person.displayName, index, ordered.length)} removed from the list.`,
    );
    requestAnimationFrame(() => {
      const target = next
        ? document.getElementById(`fill-in-remove-${next}`)
        : document.getElementById("fill-in-search");
      target?.focus();
    });
  }

  function add(person: FillInCandidate) {
    if (ordered.includes(person.participantId)) {
      return;
    }
    onAdd(person.participantId);
    setStatus(
      `${personLabel(track.names, person.displayName, ordered.length, ordered.length + 1)} added at position ${ordered.length + 1} of ${ordered.length + 1}.`,
    );
    requestAnimationFrame(() => {
      document.getElementById(`fill-in-remove-${person.participantId}`)?.focus();
    });
  }

  return (
    <div className="eligible-picker">
      <label className="visually-hidden" htmlFor="fill-in-search">
        Search eligible people
      </label>
      <div className="input-with-icon">
        <Icon name="search" size={16} />
        <input
          id="fill-in-search"
          data-field="fill-in-search"
          className="input"
          type="search"
          placeholder="Search eligible people"
          value={query}
          onChange={(event) => onQueryChange(event.target.value)}
        />
      </div>
      {mode === "ordered" ? (
        <>
          <p className="field-help">
            The bot offers down this list, one person at a time. People who joined to fill in come
            first. A participant&apos;s extra turn waits until none of them can take the track.
          </p>
          {ordered.length === 0 ? (
            <p className="field-help">The list is empty. Add a person.</p>
          ) : (
            <ol className="ordered-picker" aria-live="polite">
              {ordered.map((id, index) => {
                const person = byId.get(id);
                if (!person) {
                  return null;
                }
                return (
                  <li key={id}>
                    <span>
                      {index + 1}.{" "}
                      {personLabel(track.names, person.displayName, index, ordered.length)}
                    </span>
                    <span className="header-actions">
                      <Button
                        id={`fill-in-up-${person.participantId}`}
                        variant="quiet"
                        ariaLabel={`Move ${personLabel(track.names, person.displayName, index, ordered.length)} up`}
                        ariaDisabled={index === 0}
                        onClick={() => move(index, -1, person)}
                      >
                        Up
                      </Button>
                      <Button
                        id={`fill-in-down-${person.participantId}`}
                        variant="quiet"
                        ariaLabel={`Move ${personLabel(track.names, person.displayName, index, ordered.length)} down`}
                        ariaDisabled={index === ordered.length - 1}
                        onClick={() => move(index, 1, person)}
                      >
                        Down
                      </Button>
                      <Button
                        id={`fill-in-remove-${person.participantId}`}
                        variant="quiet"
                        ariaLabel={`Remove ${personLabel(track.names, person.displayName, index, ordered.length)} from the list`}
                        onClick={() => remove(person)}
                      >
                        Remove
                      </Button>
                    </span>
                  </li>
                );
              })}
            </ol>
          )}
          <p className="field-help" role="status" aria-live="polite">
            {status}
          </p>
        </>
      ) : null}
      {/* A list holds only list items: the empty text sits outside it. */}
      {visible.length === 0 ? (
        <p className="field-help">
          {needle || mode !== "ordered"
            ? "No eligible person matches the search."
            : "Every eligible person is in the list."}
        </p>
      ) : null}
      {visible.length === 0 ? null : (
        <div className="eligible-list" role="list">
          {visible.map((candidate, index) => {
            const extraTurnBlocked = candidate.tier === "extra_turn" && hasVolunteer;
            return (
              <div key={candidate.participantId} role="listitem">
                {mode === "single" ? (
                  <CandidateRow
                    candidate={candidate}
                    index={index}
                    total={visible.length}
                    selected={selectedId === candidate.participantId}
                    disabled={extraTurnBlocked}
                    disabledReason="A person who joined to fill in can take the track."
                    onSelect={() => onSelect(candidate.participantId)}
                  />
                ) : (
                  <div className="eligible-person eligible-person--row">
                    <span className="eligible-person__name">
                      <span>
                        {personLabel(track.names, candidate.displayName, index, visible.length)}
                      </span>
                      <span className="eligible-person__tier">
                        {tierLabel(candidate.tier)}
                        {/* D-123: Step in ranks the person higher for fill-ins. */}
                        {candidate.stepIn ? " · Will step in" : ""}
                      </span>
                    </span>
                    <PersonStats person={candidate} />
                    <Button
                      id={`fill-in-add-${candidate.participantId}`}
                      variant="secondary"
                      ariaLabel={`Add ${personLabel(
                        track.names,
                        candidate.displayName,
                        index,
                        visible.length,
                      )} to the list`}
                      onClick={() => add(candidate)}
                    >
                      Add
                    </Button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

/**
 * The one due-time control. The default is derived. The custom value is the
 * only input, and it is optional.
 */
export function TimeChoice({
  defaultDueAt,
  timezone,
  custom,
  value,
  minSeconds,
  maxSeconds,
  defaultHelp,
  customError,
  onCustomChange,
  onValueChange,
}: {
  defaultDueAt: number;
  timezone?: string;
  custom: boolean;
  value: string;
  minSeconds: number;
  maxSeconds: number;
  /** What the prefilled time is, in the event's own terms. */
  defaultHelp: string;
  /** The refusal for a custom time. */
  customError: string;
  onCustomChange: (next: boolean) => void;
  onValueChange: (next: string) => void;
}) {
  const customEpoch = zonedEpoch(value, timezone);
  const valid =
    !custom ||
    (Number.isFinite(customEpoch) && customEpoch > minSeconds && customEpoch <= maxSeconds);
  return (
    <fieldset className="time-choice">
      <legend className="field-label">Due time</legend>
      <label className="time-choice__option">
        <input
          type="radio"
          data-field="fill-in-due-choice"
          name="fill-in-due-choice"
          checked={!custom}
          onChange={() => onCustomChange(false)}
        />
        <span>
          <strong>{formatInstant(defaultDueAt, timezone)}</strong>
          <span className="field-help">{defaultHelp}</span>
        </span>
      </label>
      <label className="time-choice__option">
        <input
          type="radio"
          data-field="fill-in-due-choice"
          name="fill-in-due-choice"
          checked={custom}
          onChange={() => onCustomChange(true)}
        />
        <span>
          <strong>Custom time</strong>
          <span className="field-help">Sets the due time for this offer.</span>
        </span>
      </label>
      {custom ? (
        <ZonedDateTimeInput
          id="custom-due"
          fieldId="fill-in-due-custom"
          ariaLabel="Custom due time"
          zone={timezone}
          invalid={!valid}
          describedBy={!valid ? "custom-due-error" : undefined}
          value={value}
          onChange={onValueChange}
        />
      ) : null}
      {!valid ? (
        <p className="field-help field-help--danger" id="custom-due-error" role="alert">
          {customError}
        </p>
      ) : null}
    </fieldset>
  );
}

/**
 * One dialog for every configured fill-in flow. The decision card and the
 * matrix gap cell both mount this launcher.
 */
export function FillInLauncher({
  target,
  flow,
  timezone,
  editWindowHours,
  claimWindowHours,
  onLoadReview,
  onOffer,
  onStartList,
  onClose,
  onPassUnchanged,
}: FillInLauncherProps) {
  const [review, setReview] = useState<FillInReview | null>(null);
  const track = useTrackName();
  const queue = track.names.mode === "Queue";
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [choice, setChoice] = useState("");
  const [ordered, setOrdered] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [reloadKey, setReloadKey] = useState(0);
  const [customDue, setCustomDue] = useState(false);
  const [confirmPass, setConfirmPass] = useState(false);
  const [defaultDue] = useState(() =>
    Math.max(target.deadlineAt ?? 0, nowSecs() + editWindowHours * 3_600),
  );
  const [dueInput, setDueInput] = useState(() => formatZonedField(defaultDue, timezone));
  const loadReviewRef = useRef(onLoadReview);
  loadReviewRef.current = onLoadReview;

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError("");
    loadReviewRef
      .current(target.trackCode, target.roundNo)
      .then((next) => {
        if (cancelled) {
          return;
        }
        setReview(next);
        const first = next.candidates[0];
        setChoice(first?.participantId ?? "");
        setOrdered(next.candidates.map((candidate) => candidate.participantId));
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setLoadError(error instanceof Error ? error.message : String(error));
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [reloadKey, target.trackCode, target.roundNo]);

  const candidates = review?.candidates ?? [];
  const selected = candidates.find((candidate) => candidate.participantId === choice);
  const hasVolunteer = candidates.some((candidate) => candidate.tier === "volunteer");
  const offerCandidate =
    selected && !(selected.tier === "extra_turn" && hasVolunteer)
      ? selected
      : candidates.find((candidate) => !(candidate.tier === "extra_turn" && hasVolunteer));
  const flowLabel =
    flow === "auto_chain"
      ? "The bot normally offers this track down the ranked list, one person at a time, for up to three offers."
      : null;

  function move(index: number, change: -1 | 1) {
    const next = [...ordered];
    [next[index], next[index + change]] = [next[index + change]!, next[index]!];
    setOrdered(next);
  }

  async function passUnchanged() {
    setBusy(true);
    setActionError("");
    try {
      await onPassUnchanged();
      onClose();
    } catch (error) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function submit() {
    setBusy(true);
    setActionError("");
    try {
      if (flow === "host_list") {
        await onStartList(ordered);
      } else if (offerCandidate) {
        const dueAt = customDue ? zonedEpoch(dueInput, timezone) : undefined;
        if (customDue && !dueValid) {
          throw new Error("Choose a future due time within 14 days.");
        }
        await onOffer(offerCandidate.participantId, dueAt);
      }
      onClose();
    } catch (error) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  const empty = !loading && !loadError && candidates.length === 0;
  const canPass = empty && (review?.passable ?? false);
  // The engine takes a future time within 14 days. The field and the primary
  // button read the same bounds.
  const dueMin = nowSecs();
  const dueMax = dueMin + 14 * 86_400;
  const dueValid =
    !customDue ||
    (Number.isFinite(zonedEpoch(dueInput, timezone)) &&
      zonedEpoch(dueInput, timezone) > dueMin &&
      zonedEpoch(dueInput, timezone) <= dueMax);
  const primaryLabel =
    flow === "host_list"
      ? `Start list${ordered.length > 0 ? ` (${ordered.length})` : ""}`
      : offerCandidate
        ? track.names.hidden
          ? "Offer"
          : `Offer to ${offerCandidate.displayName}`
        : "Offer";

  const focusedFirstLoad = useRef(false);
  useEffect(() => {
    if (loading || focusedFirstLoad.current) {
      return;
    }
    focusedFirstLoad.current = true;
    // Never focus the pass action: it is irreversible and it is not the
    // default. An empty dialog opens on Cancel; a full one on its offer.
    const id = loadError
      ? "fill-in-retry"
      : candidates.length === 0
        ? "fill-in-cancel"
        : "fill-in-primary";
    document.getElementById(id)?.focus();
  }, [loading, loadError, candidates.length]);

  useEffect(() => {
    if (confirmPass) {
      document.getElementById("fill-in-keep")?.focus();
    }
  }, [confirmPass]);

  return (
    <Dialog
      title="Assign a fill-in"
      initialFocusId="fill-in-cancel"
      onClose={onClose}
      closeDisabled={busy}
      busy={busy}
      footer={
        empty ? (
          <>
            <p className="dialog__footer-note">
              {canPass
                ? queue
                  ? "Passing ends this turn for the track. It goes on unchanged. You cannot undo it."
                  : "Passing ends this round for the track. It goes on unchanged when the next round opens. You cannot undo it."
                : "No action is available from this dialog. Close it and resolve the turn from the mission card."}
            </p>
            <Button id="fill-in-cancel" variant="secondary" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            {canPass ? (
              <Button
                id="fill-in-pass"
                variant="danger"
                actionId="pass-fill-in"
                onClick={() => setConfirmPass(true)}
                disabled={busy}
              >
                Pass unchanged
              </Button>
            ) : null}
          </>
        ) : (
          <>
            <Button id="fill-in-cancel" variant="secondary" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            <Button
              id="fill-in-primary"
              variant="primary"
              actionId={flow === "host_list" ? "start-fill-in-list" : "offer-fill-in"}
              flowStep="send-offer"
              disabled={
                loading ||
                busy ||
                (flow === "host_list" ? ordered.length === 0 : !offerCandidate || !dueValid)
              }
              onClick={submit}
            >
              {busy ? "Sending…" : primaryLabel}
            </Button>
          </>
        )
      }
    >
      {flowLabel ? <p className="dialog__copy">{flowLabel}</p> : null}
      <TargetSummary target={target} timezone={timezone} />

      {loading ? (
        <p className="field-help" role="status">
          Loading eligible people…
        </p>
      ) : loadError ? (
        <div className="dialog__blocked" role="alert">
          <strong>Eligible people did not load.</strong>
          <p>{loadError}</p>
          <Button
            id="fill-in-retry"
            variant="secondary"
            onClick={() => setReloadKey((current) => current + 1)}
          >
            Retry
          </Button>
        </div>
      ) : empty ? (
        <div className="fill-in-empty">
          <p>
            <strong>No one can take this track now.</strong> This is not a failure. Every active
            person has a reason.
          </p>
          <IneligibleList people={review?.ineligible ?? []} open />
          {confirmPass ? (
            <div className="fill-in-confirm" role="alert">
              <p>
                <strong>Pass {track.name(target.trackCode)} unchanged?</strong> It goes on unchanged
                {queue ? "when the next offer goes out" : "when the next round opens"}. This cannot
                be undone.
              </p>
              <div className="header-actions">
                <Button
                  id="fill-in-keep"
                  variant="secondary"
                  onClick={() => {
                    setConfirmPass(false);
                    requestAnimationFrame(() => document.getElementById("fill-in-pass")?.focus());
                  }}
                  disabled={busy}
                >
                  Keep the track open
                </Button>
                <Button
                  id="fill-in-confirm-pass"
                  variant="danger"
                  actionId="pass-fill-in"
                  onClick={passUnchanged}
                  disabled={busy}
                >
                  {busy ? "Passing…" : "Pass the track unchanged"}
                </Button>
              </div>
            </div>
          ) : null}
          {actionError ? (
            <p className="dialog__error" role="alert">
              {actionError}
            </p>
          ) : null}
        </div>
      ) : (
        <>
          {flow === "auto_chain" ? (
            <section className="chain-preview" aria-label="Automatic chain order">
              <h3>Chain preview</h3>
              <ol>
                {candidates.slice(0, 3).map((candidate, index) => (
                  <li key={candidate.participantId}>
                    <span className="chain-preview__rank">{index + 1}</span>
                    <span>
                      <span className="eligible-person__name">
                        {personLabel(track.names, candidate.displayName, index, candidates.length)}
                      </span>
                      <span className="eligible-person__tier">
                        {tierLabel(candidate.tier)}
                        {/* D-123: Step in ranks the person higher for fill-ins. */}
                        {candidate.stepIn ? " · Will step in" : ""}
                      </span>
                    </span>
                    <PersonStats person={candidate} />
                  </li>
                ))}
              </ol>
              <p className="field-help">
                Offering now takes the first person and stops the automatic chain.
              </p>
            </section>
          ) : null}

          {flow === "host_list" ? (
            <EligiblePersonPicker
              mode="ordered"
              candidates={candidates}
              ordered={ordered}
              query={query}
              onQueryChange={setQuery}
              onSelect={() => undefined}
              onAdd={(id) =>
                setOrdered((current) => (current.includes(id) ? current : [...current, id]))
              }
              onMove={move}
              onRemove={(id) => setOrdered((current) => current.filter((entry) => entry !== id))}
            />
          ) : flow === "auto_chain" ? (
            <details className="fill-in-override">
              <summary>
                <Icon name="chevron-down" size={16} />
                Choose another person
              </summary>
              <EligiblePersonPicker
                mode="single"
                candidates={candidates}
                selectedId={choice}
                ordered={[]}
                query={query}
                onQueryChange={setQuery}
                onSelect={setChoice}
                onAdd={() => undefined}
                onMove={() => undefined}
                onRemove={() => undefined}
              />
            </details>
          ) : (
            <>
              {/* The label sits with its candidate, not between groups. */}
              <div className="field">
                <p className="field-label">Offer to</p>
                <CandidateSummary candidate={offerCandidate ?? candidates[0]!} />
              </div>
              <details className="fill-in-override">
                <summary>
                  <Icon name="chevron-down" size={16} />
                  Choose another person
                </summary>
                <EligiblePersonPicker
                  mode="single"
                  candidates={candidates}
                  selectedId={choice}
                  ordered={[]}
                  query={query}
                  onQueryChange={setQuery}
                  onSelect={setChoice}
                  onAdd={() => undefined}
                  onMove={() => undefined}
                  onRemove={() => undefined}
                />
              </details>
            </>
          )}

          {flow === "host_list" ? (
            <p className="field-help">
              Each offer waits up to {countOf(claimWindowHours, "hour")} for a claim. A claim sets
              the due time {countOf(editWindowHours, "hour")} later.
            </p>
          ) : (
            <TimeChoice
              defaultDueAt={defaultDue}
              timezone={timezone}
              custom={customDue}
              value={dueInput}
              minSeconds={dueMin}
              maxSeconds={dueMax}
              defaultHelp={
                target.deadlineAt
                  ? `The ${queue ? "turn" : "round"} deadline, or ${countOf(editWindowHours, "hour")} from now if that is later.`
                  : `${countOf(editWindowHours, "hour")} from now. The ${queue ? "turn" : "round"} has no deadline yet.`
              }
              customError="Choose a future due time within 14 days."
              onCustomChange={setCustomDue}
              onValueChange={setDueInput}
            />
          )}
          <IneligibleList people={review?.ineligible ?? []} open={false} />
          {actionError ? (
            <p className="dialog__error" role="alert">
              {actionError}
            </p>
          ) : null}
        </>
      )}
    </Dialog>
  );
}
