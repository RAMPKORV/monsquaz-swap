import { useEffect, useMemo, useRef, useState } from "react";
import type {
  EventSummary,
  FillInCandidate,
  FillInIneligible,
  FillInReview,
} from "./types";
import { Button, Dialog } from "./components";
import { Icon } from "./icons";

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
  /** The claim window for a chain or list offer. */
  claimWindowHours: number;
  onLoadReview: (
    trackCode: string,
    roundNo: number,
  ) => Promise<FillInReview>;
  onOffer: (participantId: string, dueAt?: number) => Promise<void>;
  onStartList: (participantIds: string[]) => Promise<void>;
  onClose: () => void;
  onChangeFlow: () => void;
  onPassUnchanged: () => Promise<void>;
};

const tierLabel = (tier: FillInCandidate["tier"]) =>
  tier === "volunteer" ? "Dedicated fill-in" : "Seeded participant · extra turn";

function formatLocal(epochSeconds: number, timezone?: string) {
  return new Intl.DateTimeFormat("en-GB", {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    timeZone: timezone,
    timeZoneName: "short",
  }).format(new Date(epochSeconds * 1000));
}

function fromDateTimeInput(value: string) {
  return new Date(value).getTime() / 1000;
}

function toDateTimeInput(epochSeconds: number) {
  const offset = new Date(epochSeconds * 1000).getTimezoneOffset() * 60_000;
  return new Date(epochSeconds * 1000 - offset).toISOString().slice(0, 16);
}

/** Read-only subject. Round, track, holder or state, and the round deadline. */
export function TargetSummary({
  target,
  timezone,
}: {
  target: FillInTarget;
  timezone?: string;
}) {
  const holder = target.holderName
    ? target.holderState
      ? `${target.holderName} · ${target.holderState}`
      : target.holderName
    : target.holderState ?? "No holder";
  return (
    <dl className="target-summary" aria-label="Fill-in target">
      <div>
        <dt>Round</dt>
        <dd>{target.roundNo}</dd>
      </div>
      <div>
        <dt>Track</dt>
        <dd>
          <code>{target.trackCode}</code>
        </dd>
      </div>
      <div>
        <dt>Holder</dt>
        <dd>{holder}</dd>
      </div>
      <div>
        <dt>Round deadline</dt>
        <dd>
          {target.deadlineAt
            ? formatLocal(target.deadlineAt, timezone)
            : "Round is not open yet"}
        </dd>
      </div>
    </dl>
  );
}

function PersonStats({
  person,
}: {
  person: Pick<FillInCandidate, "seen" | "cap" | "edits">;
}) {
  return (
    <span className="eligible-person__stats">
      seen {person.seen}/{person.cap} · {person.edits}{" "}
      {person.edits === 1 ? "edit" : "edits"}
    </span>
  );
}

function CandidateRow({
  candidate,
  selected,
  disabled,
  disabledReason,
  onSelect,
}: {
  candidate: FillInCandidate;
  selected?: boolean;
  disabled?: boolean;
  disabledReason?: string;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      className={`eligible-person${selected ? " eligible-person--selected" : ""}`}
      aria-pressed={selected}
      disabled={disabled}
      onClick={onSelect}
    >
      <span className="eligible-person__name">
        <span>{candidate.displayName}</span>
        <span className="eligible-person__tier">{tierLabel(candidate.tier)}</span>
      </span>
      <PersonStats person={candidate} />
      {disabled && disabledReason ? (
        <span className="eligible-person__reason">{disabledReason}</span>
      ) : null}
    </button>
  );
}

function CandidateSummary({ candidate }: { candidate: FillInCandidate }) {
  return (
    <div className="eligible-person eligible-person--selected">
      <span className="eligible-person__name">
        <span>{candidate.displayName}</span>
        <span className="eligible-person__tier">{tierLabel(candidate.tier)}</span>
      </span>
      <PersonStats person={candidate} />
    </div>
  );
}

function IneligibleList({
  people,
  open,
}: {
  people: FillInIneligible[];
  open: boolean;
}) {
  if (people.length === 0) {
    return null;
  }
  return (
    <details className="eligible-ineligible" open={open}>
      <summary>
        {people.length} {people.length === 1 ? "person cannot" : "people cannot"}{" "}
        take it now
      </summary>
      <ul role="list">
        {people.map((person) => (
          <li key={person.participantId}>
            <span className="eligible-person__name">{person.displayName}</span>
            <PersonStats person={person} />
            <span className="eligible-person__reason">{person.reason}.</span>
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
  const hasVolunteer = candidates.some(
    (candidate) => candidate.tier === "volunteer",
  );
  const needle = query.trim().toLowerCase();
  const visible = candidates.filter((candidate) =>
    candidate.displayName.toLowerCase().includes(needle),
  );
  const byId = useMemo(
    () => new Map(candidates.map((candidate) => [candidate.participantId, candidate])),
    [candidates],
  );
  return (
    <div className="eligible-picker">
      <label className="visually-hidden" htmlFor="fill-in-search">
        Search eligible people
      </label>
      <div className="input-with-icon">
        <Icon name="search" size={16} />
        <input
          id="fill-in-search"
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
            The bot offers down this list, one person at a time. A dedicated
            fill-in waits behind no one. An extra turn waits until no dedicated
            fill-in is eligible.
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
                      {index + 1}. {person.displayName}
                    </span>
                    <span className="header-actions">
                      <Button
                        variant="quiet"
                        ariaLabel={`Move ${person.displayName} up`}
                        disabled={index === 0}
                        onClick={() => onMove(index, -1)}
                      >
                        Up
                      </Button>
                      <Button
                        variant="quiet"
                        ariaLabel={`Move ${person.displayName} down`}
                        disabled={index === ordered.length - 1}
                        onClick={() => onMove(index, 1)}
                      >
                        Down
                      </Button>
                      <Button
                        variant="quiet"
                        ariaLabel={`Remove ${person.displayName} from the list`}
                        onClick={() => onRemove(id)}
                      >
                        Remove
                      </Button>
                    </span>
                  </li>
                );
              })}
            </ol>
          )}
        </>
      ) : null}
      <div className="eligible-list" role="list">
        {visible.length === 0 ? (
          <p className="field-help">No eligible person matches the search.</p>
        ) : (
          visible.map((candidate) => {
            const extraTurnBlocked =
              candidate.tier === "extra_turn" && hasVolunteer;
            const inList = ordered.includes(candidate.participantId);
            return (
              <div key={candidate.participantId} role="listitem">
                {mode === "single" ? (
                  <CandidateRow
                    candidate={candidate}
                    selected={selectedId === candidate.participantId}
                    disabled={extraTurnBlocked}
                    disabledReason="A dedicated fill-in can take the track."
                    onSelect={() => onSelect(candidate.participantId)}
                  />
                ) : (
                  <div className="eligible-person eligible-person--row">
                    <span className="eligible-person__name">
                      <span>{candidate.displayName}</span>
                      <span className="eligible-person__tier">
                        {tierLabel(candidate.tier)}
                      </span>
                    </span>
                    <PersonStats person={candidate} />
                    <Button
                      variant="secondary"
                      disabled={inList}
                      ariaLabel={`Add ${candidate.displayName} to the list`}
                      onClick={() => onAdd(candidate.participantId)}
                    >
                      {inList ? "Added" : "Add"}
                    </Button>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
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
  onCustomChange,
  onValueChange,
}: {
  defaultDueAt: number;
  timezone?: string;
  custom: boolean;
  value: string;
  onCustomChange: (next: boolean) => void;
  onValueChange: (next: string) => void;
}) {
  return (
    <fieldset className="time-choice">
      <legend className="field-label">Due time</legend>
      <label className="time-choice__option">
        <input
          type="radio"
          name="fill-in-due-choice"
          checked={!custom}
          onChange={() => onCustomChange(false)}
        />
        <span>
          <strong>Default</strong>
          <span className="field-help">
            {formatLocal(defaultDueAt, timezone)}. The later of the round
            deadline and the fill-in edit window.
          </span>
        </span>
      </label>
      <label className="time-choice__option">
        <input
          type="radio"
          name="fill-in-due-choice"
          checked={custom}
          onChange={() => onCustomChange(true)}
        />
        <span>
          <strong>Custom time</strong>
          <span className="field-help">
            Your local time. This replaces the edit window for this offer.
          </span>
        </span>
      </label>
      {custom ? (
        <input
          className="input"
          type="datetime-local"
          aria-label="Custom due time"
          value={value}
          onChange={(event) => onValueChange(event.target.value)}
        />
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
  onChangeFlow,
  onPassUnchanged,
}: FillInLauncherProps) {
  const [review, setReview] = useState<FillInReview | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [choice, setChoice] = useState("");
  const [ordered, setOrdered] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [reloadKey, setReloadKey] = useState(0);
  const [customDue, setCustomDue] = useState(false);
  const [defaultDue] = useState(() =>
    Math.max(
      target.deadlineAt ?? 0,
      Math.floor(Date.now() / 1000) + editWindowHours * 3_600,
    ),
  );
  const [dueInput, setDueInput] = useState(() => toDateTimeInput(defaultDue));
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
  const selected = candidates.find(
    (candidate) => candidate.participantId === choice,
  );
  const hasVolunteer = candidates.some(
    (candidate) => candidate.tier === "volunteer",
  );
  const offerCandidate =
    selected && !(selected.tier === "extra_turn" && hasVolunteer)
      ? selected
      : candidates.find(
          (candidate) =>
            !(candidate.tier === "extra_turn" && hasVolunteer),
        );
  const flowLabel =
    flow === "host_appoints"
      ? "You appoint one person. A decline or an expiry opens a host decision."
      : flow === "auto_chain"
        ? "The bot normally offers this track down the ranked list, one person at a time, for up to three offers."
        : "The bot offers this track down your ordered list, one person at a time.";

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
        const dueAt = customDue ? fromDateTimeInput(dueInput) : undefined;
        if (customDue && !Number.isFinite(dueAt)) {
          throw new Error("Enter a valid due time.");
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
  const primaryLabel =
    flow === "host_list"
      ? `Start list${ordered.length > 0 ? ` (${ordered.length})` : ""}`
      : offerCandidate
        ? `Offer to ${offerCandidate.displayName}`
        : "Offer";

  return (
    <Dialog
      title="Assign a fill-in"
      initialFocusId="fill-in-primary"
      onClose={onClose}
      footer={
        empty ? (
          <>
            <Button variant="secondary" onClick={onChangeFlow} disabled={busy}>
              Change fill-in flow
            </Button>
            <Button
              id="fill-in-primary"
              variant="primary"
              onClick={passUnchanged}
              disabled={busy}
            >
              {busy ? "Passing…" : "Pass unchanged"}
            </Button>
          </>
        ) : (
          <>
            <Button variant="secondary" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            <Button
              id="fill-in-primary"
              variant="primary"
              disabled={
                loading ||
                busy ||
                (flow === "host_list"
                  ? ordered.length === 0
                  : !offerCandidate)
              }
              onClick={submit}
            >
              {busy ? "Sending…" : primaryLabel}
            </Button>
          </>
        )
      }
    >
      <p className="dialog__copy">{flowLabel}</p>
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
            variant="secondary"
            onClick={() => setReloadKey((current) => current + 1)}
          >
            Retry
          </Button>
        </div>
      ) : empty ? (
        <div className="fill-in-empty">
          <p>
            <strong>No one can take this track now.</strong> Every active
            person has a reason.
          </p>
          <IneligibleList people={review?.ineligible ?? []} open />
          <p className="field-help">
            Pass the track unchanged when the round opens, or change the
            fill-in flow before the next stranded track.
          </p>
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
                        {candidate.displayName}
                      </span>
                      <span className="eligible-person__tier">
                        {tierLabel(candidate.tier)}
                      </span>
                    </span>
                    <PersonStats person={candidate} />
                  </li>
                ))}
              </ol>
              <p className="field-help">
                Offering now takes the first person and stops the automatic
                chain.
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
                setOrdered((current) =>
                  current.includes(id) ? current : [...current, id],
                )
              }
              onMove={move}
              onRemove={(id) =>
                setOrdered((current) => current.filter((entry) => entry !== id))
              }
            />
          ) : flow === "auto_chain" ? (
            <details className="fill-in-override">
              <summary>Choose another person</summary>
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
              <p className="field-label">Offer to</p>
              <CandidateSummary candidate={offerCandidate ?? candidates[0]!} />
              <details className="fill-in-override">
                <summary>Choose another person</summary>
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
              Each offer waits up to {claimWindowHours} hours for a claim. A
              claim starts a {editWindowHours}-hour edit window.
            </p>
          ) : (
            <TimeChoice
              defaultDueAt={defaultDue}
              timezone={timezone}
              custom={customDue}
              value={dueInput}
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
