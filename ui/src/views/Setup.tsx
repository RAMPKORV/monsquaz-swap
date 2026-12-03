import { useEffect, useRef, useState, type ReactNode } from "react";
import type { EventDraft, EventSummary, SetupData, SetupReadiness } from "../types";
import { Button, Field, PageHeader, Skeleton, Toggle } from "../components";
import { Icon } from "../icons";
import { JoinInstructions } from "./JoinInstructions";
import { earlySignupLine } from "./mission/phase";
import { claimCapSentence } from "../components/claimCap";
import { StatusPostToggle } from "../StatusPostToggle";
import { countOf, messages } from "../i18n";

function stepEntries(editing: boolean) {
  return [
    { id: "basics", label: "Basics", detail: "Name, mode, windows" },
    {
      id: "files",
      label: "Starter pack",
      detail: "Optional",
    },
    { id: "groups", label: "Groups", detail: "Rotation and cadence" },
    {
      id: "review",
      label: "Review",
      detail: editing ? "Check and save" : "Check and create",
    },
  ];
}

/** The create path keeps the name first and puts the rest in Advanced. */
export function createSteps() {
  return [
    { id: "start", label: "Name the event", detail: "Name and size" },
    { id: "review", label: "Review", detail: "Check and create" },
  ];
}

function stepIntro(index: number, editing: boolean): string {
  return [
    "Set the name, mode, and deadline windows.",
    "Choose the starter pack and how its samples are reviewed.",
    "Decide how people rotate for a large classic event.",
    editing
      ? "Check the shape, then save your changes."
      : "Check the shape, then create the event.",
  ][index]!;
}

/** The formats an event without a starter pack takes (D-087). */
const DEFAULT_FORMATS = ["it", "mptm", "xm", "mod", "s3m", "mtm", "669", "wav", "flac", "mp3"];

const NAME_FAILURE = "Add an event name to continue.";
/** S9: the engine locks the settings when the host closes joining. */
const LOCK_SENTENCE =
  "The settings lock when you close joining. After that you can still change the round length, the extension rule, and auto-skip.";
const RELEASE_FAILURE = "Use a 24-hour time, for example 18:00.";

/**
 * The event shape in one plain sentence (R1 #4). D-117: the round count
 * follows the number of people; the host can set a maximum.
 */
export function shapeSummary(draft: EventDraft): string {
  if (draft.mode === "Queue") {
    const cap = draft.queueClaimsPerParticipant;
    return cap === null
      ? "Each person edits as many tracks as the queue allows."
      : `Each person edits up to ${countOf(cap, "track")}.`;
  }
  if (draft.rounds !== null) {
    return `The round count follows the number of people, up to ${countOf(draft.rounds + 1, "round")}.`;
  }
  return draft.handoffPolicy === "Strict"
    ? "The round count follows the number of people. Each person edits every other track once."
    : "The round count follows the number of people. Each person edits up to their claim cap.";
}

function claimReminderInvalid(draft: EventDraft): boolean {
  return (
    draft.mode === "Queue" &&
    draft.claimReminderHours !== null &&
    (!Number.isInteger(draft.claimReminderHours) ||
      draft.claimReminderHours < 1 ||
      draft.claimReminderHours >= draft.claimWindowHours)
  );
}

/** One failure sentence for the claim reminder, wherever it shows. */
function claimReminderFailure(draft: EventDraft): string | null {
  if (!claimReminderInvalid(draft)) {
    return null;
  }
  const hours = draft.claimReminderHours!;
  if (hours >= 1 && Number.isInteger(hours)) {
    return `The claim reminder must be before the end of the ${draft.claimWindowHours}-hour claim window.`;
  }
  return draft.claimWindowHours > 2
    ? `Enter a claim reminder from 1 to ${draft.claimWindowHours - 1} hours.`
    : "Set a longer claim window before you add a claim reminder.";
}

function releaseTimeInvalid(draft: EventDraft): boolean {
  return draft.mode === "Queue" && !/^([01]\d|2[0-3]):[0-5]\d$/.test(draft.queueReleaseTime);
}

/** True when a value is not a whole number in the allowed range (MSW-276). */
function outOfRange(value: number | null, min: number, max: number): boolean {
  return value !== null && (!Number.isInteger(value) || value < min || value > max);
}

/**
 * The most editing rounds the event can hold: the other seeded tracks, and the
 * participation limit. A strict event edits every track in every round.
 */
function roundsLimit(draft: EventDraft, derivedRounds: number | null): number {
  const policy = draft.handoffPolicy === "Strict" ? 20 : 40;
  return derivedRounds === null ? policy : Math.min(policy, Math.max(1, derivedRounds));
}

/**
 * The refusal at the rounds field. It names the range that the field allows.
 * I1: the field counts every round, Round 1 included (D-116); the draft
 * stores the rounds after Round 1.
 */
function roundsRangeFailure(draft: EventDraft, derivedRounds: number | null): string | null {
  const limit = roundsLimit(draft, derivedRounds);
  if (!outOfRange(draft.rounds, 1, limit)) {
    return null;
  }
  return limit === 1
    ? "Enter 2 rounds, or leave the field empty."
    : `Enter 2 to ${limit + 1} rounds, or leave the field empty.`;
}

/** The claim cap is the per-person limit. Enter 1 to 40. */
function claimCapFailure(draft: EventDraft): string | null {
  return outOfRange(draft.queueClaimsPerParticipant, 1, 40)
    ? "Enter a claim cap from 1 to 40."
    : null;
}

function expectedTracksFailure(draft: EventDraft): string | null {
  return outOfRange(draft.queueExpectedSongs, 1, 1000) ? "Enter 1 to 1000 expected tracks." : null;
}

/** Manual groups: 1 to 4 groups, 2 to 20 people in each group. */
function groupCountFailure(draft: EventDraft): string | null {
  return draft.mode !== "Queue" &&
    draft.groupMode === "Manual" &&
    outOfRange(draft.groupCount, 1, 4)
    ? "Enter 1 to 4 groups."
    : null;
}

function groupSizeFailure(draft: EventDraft): string | null {
  return draft.mode !== "Queue" &&
    draft.groupMode === "Manual" &&
    outOfRange(draft.groupSize, 2, 20)
    ? "Enter 2 to 20 people in each group."
    : null;
}

function groupsFailure(draft: EventDraft): string | null {
  return groupCountFailure(draft) ?? groupSizeFailure(draft);
}

/** The time windows that the event stores in hours. */
function claimWindowFailure(draft: EventDraft): string | null {
  return draft.mode === "Queue" && outOfRange(draft.claimWindowHours, 1, 48)
    ? "Enter a claim window from 1 to 48 hours."
    : null;
}

function roundWindowFailure(draft: EventDraft): string | null {
  // The engine makes a classic round at least as long as the claim window,
  // because the claim window ends at the round deadline. Do not offer 12 hours
  // when the save will refuse it.
  const min = draft.mode === "Classic" ? Math.max(24, draft.claimWindowHours) : 1;
  return outOfRange(draft.roundWindowHours, min, 336)
    ? `Enter ${draft.mode === "Queue" ? "an edit window" : "a round window"} from ${min} to 336 hours.`
    : null;
}

function fillInClaimWindowFailure(draft: EventDraft): string | null {
  return draft.fillInFlow !== "host_appoints" && outOfRange(draft.fillInClaimWindowHours, 1, 48)
    ? "Enter a fill-in claim window from 1 to 48 hours."
    : null;
}

function fillInWindowFailure(draft: EventDraft): string | null {
  return draft.fillInFlow !== "host_appoints" && outOfRange(draft.fillInWindowHours, 1, 336)
    ? "Enter a fill-in edit window from 1 to 336 hours."
    : null;
}

function timingFailure(draft: EventDraft): string | null {
  return (
    claimWindowFailure(draft) ??
    roundWindowFailure(draft) ??
    fillInClaimWindowFailure(draft) ??
    fillInWindowFailure(draft)
  );
}

/** A round count below the plan's exchange rounds would drop a planned round. */
function roundsBelowPlan(draft: EventDraft, minimum: number): boolean {
  return draft.mode !== "Queue" && minimum > 0 && draft.rounds !== null && draft.rounds < minimum;
}

/** The refusal in one sentence: the field and the button repeat it. */
function roundsFailure(
  draft: EventDraft,
  minimum: number,
  derivedRounds: number | null,
): string | null {
  const range = roundsRangeFailure(draft, derivedRounds);
  if (range) {
    return range;
  }
  return roundsBelowPlan(draft, minimum)
    ? `The event already has ${countOf(minimum + 1, "round")}. A lower maximum would drop a planned round.`
    : null;
}

/** The one reason the bot and its channels block the primary action. */
function readinessFailure(readiness: SetupReadiness | null): string | null {
  if (!readiness) {
    return null;
  }
  if (!readiness.botConfigured) {
    return "Connect the bot before you create the event.";
  }
  if (!readiness.server || !readiness.announcementChannel || !readiness.revealChannel) {
    return "Choose the server and both channels before you create the event.";
  }
  return null;
}

export function SetupView({
  data,
  timezone,
  readiness,
  onAction,
  problem,
  onCreate,
  onSave,
}: {
  data: SetupData;
  timezone?: string;
  readiness: SetupReadiness | null;
  onAction: (label: string) => void;
  /** A refusal or a failure from the last save (MSW-202). */
  problem?: string | null;
  onCreate: (draft: EventDraft) => void;
  onSave: (draft: EventDraft) => void;
}) {
  const editing = data.event !== null;
  const [step, setStep] = useState(() => {
    const initial = new URLSearchParams(window.location.search).get("step");
    // The create path has two steps: name, then the consequence summary. The
    // edit path keeps its four steps.
    const last = editing ? 3 : 1;
    if (initial === "review") {
      return last;
    }
    const numeric = Number(initial);
    return Number.isInteger(numeric) && numeric >= 0 && numeric <= last ? numeric : 0;
  });
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const footerRef = useRef<HTMLDivElement | null>(null);
  const firstStep = useRef(true);
  // The sticky action bar covers the content it floats over. Reserve its exact
  // height below the card, so the last help line can scroll clear of it.
  const [footerHeight, setFooterHeight] = useState(0);

  useEffect(() => {
    const measure = () => setFooterHeight(footerRef.current?.offsetHeight ?? 0);
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);

  useEffect(() => {
    if (firstStep.current) {
      firstStep.current = false;
      return;
    }
    titleRef.current?.focus({ preventScroll: true });
  }, [step]);

  const draftKey = `msw.setup.draft.${data.event?.id ?? "new"}`;
  const [draft, setDraft] = useState<EventDraft>(() => {
    // A locked event shows the stored values. An unsaved draft from before the
    // lock would make the engine refuse a field that the page cannot show
    // (MSW-202).
    if (data.locked) {
      return data.draft;
    }
    const stored = window.sessionStorage.getItem(draftKey);
    if (stored) {
      try {
        return { ...data.draft, ...(JSON.parse(stored) as EventDraft) };
      } catch {
        // A corrupt draft is ignored. The engine draft is the source.
      }
    }
    return data.draft;
  });

  useEffect(() => {
    if (!data.locked) {
      window.sessionStorage.setItem(draftKey, JSON.stringify(draft));
    }
  }, [draft, draftKey, data.locked]);

  function startAnotherEvent() {
    window.sessionStorage.removeItem(draftKey);
    onCreate(draft);
  }

  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("focus") === "queue-settings") {
      document.getElementById("queue-settings")?.scrollIntoView?.({ block: "start" });
    }
  }, [draft.mode]);
  const activeSteps =
    draft.mode === "Queue"
      ? stepEntries(editing).map((entry) =>
          entry.id === "groups"
            ? { ...entry, label: "Queue", detail: "Claims and releases" }
            : entry,
        )
      : stepEntries(editing);
  const steps = editing ? activeSteps : createSteps();

  function update<K extends keyof EventDraft>(key: K, value: EventDraft[K]) {
    setDraft((current) => ({ ...current, [key]: value }));
  }

  // The app derives the editing rounds from the seeded tracks: one round per
  // other track. A stored cap wins, and the field stays editable.
  const derivedRounds = data.event && data.event.tracks > 1 ? data.event.tracks - 1 : null;
  const reminderFailure = claimReminderFailure(draft);
  const releaseInvalid = releaseTimeInvalid(draft);
  const roundsErrorMessage = roundsFailure(draft, data.minExchangeRounds, derivedRounds);
  // Every impossible number is refused where the host typed it (MSW-276).
  const draftFailure =
    roundsErrorMessage ??
    claimCapFailure(draft) ??
    expectedTracksFailure(draft) ??
    groupsFailure(draft) ??
    timingFailure(draft);
  const nameMissing = draft.name.trim().length === 0;
  const canContinue =
    !(step === 0 && nameMissing) && !reminderFailure && !releaseInvalid && !draftFailure;
  const isLast = step === steps.length - 1;
  const locked = editing && data.locked;
  // A refused round length belongs at its field, where the fix is.
  const roundsProblem = problem && /(exchange|editing) rounds/i.test(problem) ? problem : null;
  const pageProblem = problem && !(roundsProblem && step === 0 && !locked) ? problem : null;
  const editable = new Set(data.editable);
  const lengthFailure =
    locked &&
    editable.has("round_length") &&
    outOfRange(draft.roundWindowHours, data.roundLengthMinHours, data.roundLengthMaxHours)
      ? `Enter ${draft.mode === "Queue" ? "an edit window" : "a round window"} from ${
          data.roundLengthMinHours
        } to ${data.roundLengthMaxHours} hours.`
      : null;
  const canSave =
    draft.name.trim().length > 0 && !reminderFailure && !draftFailure && !lengthFailure;
  const readinessBlock = readinessFailure(readiness);
  // A step is complete by its own state, not by its position: a host can jump
  // straight to Review, and an empty name is not a finished Basics step.
  const stepComplete = [
    !nameMissing && !reminderFailure && !releaseInvalid && !draftFailure,
    true,
    draft.mode === "Queue" ||
      draft.groupMode !== "Manual" ||
      (draft.groupCount >= 1 && draft.groupSize >= 2),
    false,
  ];
  const stepState = (index: number) =>
    index === step ? "current" : stepComplete[index] ? "done" : "next";
  // A disabled Continue or Create says why, next to the button. Each failure
  // has one sentence, and the field and the button repeat that same sentence.
  // Readiness gates the event that does not exist yet; editing an existing
  // event saves its settings without asking for the bot again.
  const blocker =
    (step === 0 || isLast) && nameMissing
      ? NAME_FAILURE
      : draftFailure
        ? draftFailure
        : reminderFailure
          ? reminderFailure
          : releaseInvalid
            ? RELEASE_FAILURE
            : isLast && !editing
              ? readinessBlock
              : null;

  return (
    <div
      className="view setup-view"
      style={footerHeight > 0 ? { paddingBottom: footerHeight } : undefined}
    >
      <PageHeader
        title="Event setup"
        description={
          !editing
            ? data.firstRun
              ? "Set the shape before anyone sends a first track (seed). These choices lock when you close joining."
              : "Set the shape for a new event. These choices lock when you close joining."
            : locked && editable.size === 0
              ? "The event is revealed."
              : locked
                ? "Joining is closed, so most settings are locked. You can still change the round lengths, the extension rule, and auto-skip."
                : `Change the settings of ${data.event?.name}. These choices lock when you close joining.`
        }
        actions={editing ? null : <span className="page-header__note">New event draft</span>}
      />

      {editing ? (
        <div className="banner banner--info" role="status">
          <Icon name="settings" size={18} />
          <div>
            You are editing <strong>{data.event?.name}</strong>.{" "}
            {locked
              ? editable.size === 0
                ? `Settings locked ${data.lockedWhen}. The event is revealed, so these settings stay as they are.`
                : `Settings locked ${data.lockedWhen}. Change channels, notifications, and people in their own screens.`
              : "Your changes save to this event."}
          </div>
        </div>
      ) : null}

      {data.notice ? (
        <div className="banner banner--warn" role="status">
          <Icon name="alert" size={18} />
          <div>{data.notice}</div>
        </div>
      ) : null}

      {pageProblem ? (
        <div className="banner banner--danger" role="alert">
          <Icon name="alert" size={18} />
          <div>{pageProblem}</div>
        </div>
      ) : null}

      {locked ? (
        <LockedSetup
          data={data}
          draft={draft}
          update={update}
          timezone={timezone}
          editable={editable}
          canSave={canSave}
          lengthFailure={lengthFailure}
          readiness={readiness}
          onAction={onAction}
          onSave={() => onSave(draft)}
        />
      ) : (
        <>
          {editing ? (
            <ol className="wizard-steps" aria-label="Setup steps" role="list">
              {activeSteps.map((entry, index) => {
                const state = stepState(index);
                return (
                  <li key={entry.id}>
                    <button
                      type="button"
                      className={`wizard-step wizard-step--${state}`}
                      data-state={state}
                      aria-current={index === step ? "step" : undefined}
                      onClick={() => setStep(index)}
                    >
                      {state === "done" ? (
                        <span className="wizard-step__mark" aria-hidden="true">
                          <Icon name="check" size={14} />
                        </span>
                      ) : null}
                      <span>
                        {state === "done" ? (
                          <span className="visually-hidden">Completed </span>
                        ) : null}
                        <strong>{entry.label}</strong>
                        <small>{entry.detail}</small>
                      </span>
                    </button>
                  </li>
                );
              })}
            </ol>
          ) : null}

          <section className="card wizard-card" aria-labelledby="wizard-title">
            <div className="card__header">
              <div>
                <h2 id="wizard-title" ref={titleRef} tabIndex={-1}>
                  {steps[step]?.label}
                </h2>
                <p className="card__subtitle">
                  {!editing
                    ? step === 0
                      ? "Give the event a name. The defaults work for most groups. Open Advanced to change the shape."
                      : "Check what will happen, then create the event."
                    : step === 2 && draft.mode === "Queue"
                      ? "The queue has one list for everyone. Claims and releases are set in Basics. There are no groups."
                      : stepIntro(step, editing)}
                </p>
              </div>
            </div>

            {!editing ? (
              step === 0 ? (
                <CreateStartStep
                  draft={draft}
                  update={update}
                  timezone={timezone}
                  minExchangeRounds={data.minExchangeRounds}
                  derivedRounds={derivedRounds}
                  roundsProblem={roundsProblem}
                  people={data.event?.participants ?? null}
                  tracks={data.event?.tracks ?? null}
                  maxMib={data.maxFileMib}
                />
              ) : (
                <CreateReviewStep
                  data={data}
                  draft={draft}
                  readiness={readiness}
                  onEdit={setStep}
                  onAction={onAction}
                  onStatusPost={(statusPost) => update("statusPost", statusPost)}
                />
              )
            ) : null}
            {editing && step === 0 ? (
              <BasicsStep
                draft={draft}
                update={update}
                timezone={timezone}
                minExchangeRounds={data.minExchangeRounds}
                derivedRounds={derivedRounds}
                roundsProblem={roundsProblem}
                people={data.event?.participants ?? null}
                tracks={data.event?.tracks ?? null}
              />
            ) : null}
            {editing && step === 1 ? <FilesStep maxMib={data.maxFileMib} /> : null}
            {editing && step === 2 ? (
              draft.mode === "Queue" ? (
                <div className="wizard-grid">
                  <p className="field-help">
                    The queue has no rounds and no groups. The claim window, edit window, expected
                    tracks, claim cap, and release time are in Basics.
                  </p>
                  <p className="field-help">
                    Claim reminder:{" "}
                    {draft.claimReminderHours === null
                      ? "none"
                      : `${draft.claimReminderHours} hours after the offer`}
                    . Release time: {draft.queueReleaseTime}.
                  </p>
                  <Button variant="secondary" onClick={() => setStep(0)}>
                    Edit queue settings
                  </Button>
                </div>
              ) : (
                <GroupsStep draft={draft} update={update} />
              )
            ) : null}
            {editing && step === 3 ? (
              <ReviewStep
                data={data}
                draft={draft}
                timezone={timezone}
                readiness={readiness}
                onEdit={setStep}
                onAction={onAction}
                onStatusPost={(statusPost) => update("statusPost", statusPost)}
              />
            ) : null}

            <div className="wizard-actions" ref={footerRef}>
              {step === 0 ? <span /> : null}
              {step === 0 ? null : (
                <Button variant="secondary" onClick={() => setStep(Math.max(0, step - 1))}>
                  Back
                </Button>
              )}
              {/* The reason sits beside the button it describes, inside the
                  same row, so a short window never separates the two (MSW-278). */}
              <div className="wizard-actions__submit">
                {blocker ? (
                  <div className="wizard-actions__blocker">
                    <p className="field-help" id="wizard-blocker">
                      {blocker}
                    </p>
                    {isLast && !editing && readiness?.botConfigured === false ? (
                      // The way out sits beside the dead button, not only in
                      // the readiness list below the fold (cold-start review,
                      // cycle 5).
                      <Button variant="secondary" onClick={() => onAction("Connect the bot")}>
                        Connect the bot
                      </Button>
                    ) : null}
                  </div>
                ) : null}
                {isLast ? (
                  <Button
                    variant="primary"
                    actionId={editing ? "save-event-settings" : "create-event"}
                    icon="check"
                    onClick={() => (editing ? onSave(draft) : startAnotherEvent())}
                    disabled={
                      nameMissing ||
                      Boolean(draftFailure) ||
                      Boolean(reminderFailure) ||
                      releaseInvalid ||
                      (!editing && Boolean(readinessBlock))
                    }
                    describedBy={blocker ? "wizard-blocker" : undefined}
                  >
                    {editing ? "Save changes" : "Create event"}
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    actionId="continue-setup"
                    icon="arrow-right"
                    onClick={() => setStep(step + 1)}
                    disabled={!canContinue}
                    describedBy={blocker ? "wizard-blocker" : undefined}
                  >
                    {editing ? "Continue" : "Review settings"}
                  </Button>
                )}
              </div>
            </div>
          </section>
        </>
      )}
    </div>
  );
}

/// The locked setup. The safe subset stays editable; every other setting is a
/// read-only summary with the lock time (MSW-202).
function LockedSetup({
  data,
  draft,
  update,
  timezone,
  editable,
  canSave,
  lengthFailure,
  readiness,
  onAction,
  onSave,
}: {
  data: SetupData;
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  timezone?: string;
  editable: Set<string>;
  canSave: boolean;
  /** A round length outside the phase chain's bound (MSW-276). */
  lengthFailure: string | null;
  readiness: SetupReadiness | null;
  onAction: (label: string) => void;
  onSave: () => void;
}) {
  // MSW-114: the control shows the bound that the phase chain allows, and it
  // says why it is read-only when no round can change.
  const lengthEditable = editable.has("round_length");
  // The final round length follows the round window when it is empty.
  const finalEditable = draft.mode !== "Queue" && editable.has("final_round_length");
  // The reason belongs to the next length change, so the select starts empty.
  const [reasonPicked, setReasonPicked] = useState(false);
  const lengthReason = data.roundLengthLockedReason;
  const showLength = lengthEditable || lengthReason !== null;
  const minHours = data.roundLengthMinHours;
  const maxHours = data.roundLengthMaxHours;
  const fromRound = data.roundLengthFromRound;
  const lengthHelp = lengthEditable
    ? draft.mode === "Queue"
      ? `Hours to edit and submit after a claim. The shortest is ${countOf(minHours, "hour")}. A claim that is open keeps its deadline.`
      : `New rounds use this length. The shortest is ${countOf(minHours, "hour")}: the claim window. A round that is open keeps its deadline.`
    : (lengthReason ?? "");

  return (
    <>
      {/* After the reveal nothing changes, so an empty change card is noise. */}
      {editable.size > 0 || showLength ? (
        <section className="card wizard-card" aria-labelledby="locked-change-title">
          <div className="card__header">
            <div>
              <h2 id="locked-change-title" tabIndex={-1}>
                What you can still change
              </h2>
              <p className="card__subtitle">
                These settings keep the plan, the participants, and the stored files as they are.
              </p>
            </div>
          </div>

          {showLength ? (
            <div className="form-grid">
              <Field
                label={draft.mode === "Queue" ? "Edit window" : "Round window"}
                htmlFor="locked-round-window"
                helpId="locked-round-help"
                help={lengthHelp}
              >
                <div className="number-control">
                  <input
                    id="locked-round-window"
                    data-field="locked-round-window"
                    aria-describedby={
                      lengthFailure
                        ? "locked-round-help locked-round-window-error"
                        : "locked-round-help"
                    }
                    aria-invalid={lengthFailure ? true : undefined}
                    className="input"
                    type="number"
                    min={minHours}
                    max={maxHours}
                    disabled={!lengthEditable}
                    value={draft.roundWindowHours}
                    onChange={(event) =>
                      update("roundWindowHours", Number(event.target.value) || minHours)
                    }
                  />
                  <span>hours</span>
                </div>
                {lengthFailure ? (
                  <div className="field-error" id="locked-round-window-error" role="alert">
                    {lengthFailure}
                  </div>
                ) : null}
              </Field>
              {lengthEditable ? (
                <Field
                  label="Why the length changes"
                  htmlFor="locked-round-reason"
                  helpId="locked-round-reason-help"
                  help="This reason goes in the event log."
                >
                  <select
                    id="locked-round-reason"
                    data-field="locked-round-reason"
                    aria-describedby="locked-round-reason-help"
                    className="input"
                    value={reasonPicked ? draft.roundLengthReason : ""}
                    onChange={(event) => {
                      setReasonPicked(true);
                      update(
                        "roundLengthReason",
                        event.target.value as EventDraft["roundLengthReason"],
                      );
                    }}
                  >
                    <option value="" disabled>
                      Choose a reason
                    </option>
                    <option value="too_short">The round was too short</option>
                    <option value="holiday">A holiday</option>
                    <option value="group_needs_time">The group needs time</option>
                    <option value="other">Other</option>
                  </select>
                </Field>
              ) : null}
              {fromRound !== null && lengthEditable ? (
                <p className="field-help" id="locked-round-scope">
                  This length applies from Round {fromRound} onward.
                </p>
              ) : null}
            </div>
          ) : null}
          {finalEditable ? (
            <div className="form-grid">
              <Field
                label="Final round length"
                htmlFor="locked-final-round-window"
                helpId="locked-final-round-help"
                help="Hours for the last round. Leave it empty to use the round window. Once the final round opens, its deadline stays."
              >
                <div className="number-control">
                  <input
                    id="locked-final-round-window"
                    data-field="locked-final-round-window"
                    aria-describedby="locked-final-round-help"
                    className="input"
                    type="number"
                    min={12}
                    max={336}
                    placeholder={String(draft.roundWindowHours)}
                    value={draft.finalRoundWindowHours ?? ""}
                    onChange={(event) =>
                      update(
                        "finalRoundWindowHours",
                        event.target.value === "" ? null : Number(event.target.value) || 12,
                      )
                    }
                  />
                  <span>hours</span>
                </div>
              </Field>
            </div>
          ) : null}
          {/* D-118: the engine keeps these editable after the lock. */}
          {editable.has("extension_policy") || editable.has("auto_skip") ? (
            <TurnRulesFields draft={draft} update={update} />
          ) : null}

          {editable.size > 0 ? (
            <div className="wizard-actions">
              <Button
                variant="primary"
                actionId="save-event-settings"
                icon="check"
                onClick={onSave}
                disabled={!canSave}
                describedBy={lengthFailure ? "locked-round-window-error" : undefined}
              >
                Save changes
              </Button>
            </div>
          ) : null}
        </section>
      ) : null}

      <section className="card" aria-labelledby="locked-settings-title">
        <div className="card__header">
          <div>
            <h2 id="locked-settings-title">Locked settings</h2>
            <p className="card__subtitle">
              <Icon name="lock" size={14} /> Locked {data.lockedWhen}.
              {editable.size > 0 ? " These values stay as they are." : null}
            </p>
          </div>
        </div>
        <ReviewStep
          data={data}
          draft={draft}
          timezone={timezone}
          readiness={readiness}
          onEdit={undefined}
          onAction={onAction}
          showReadiness={false}
          hideRoundWindow={showLength}
          hideFinalRound={finalEditable}
          onStatusPost={(statusPost) => update("statusPost", statusPost)}
        />
      </section>
    </>
  );
}

function NameField({
  draft,
  update,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
}) {
  return (
    <Field
      label="Event name"
      htmlFor="event-name"
      helpId="event-name-help"
      help="Participants see this name in the announcement and reveal posts."
    >
      <input
        id="event-name"
        data-field="event-name"
        aria-describedby="event-name-help"
        className="input"
        value={draft.name}
        placeholder="For example, Spring Swap 2027"
        onChange={(event) => update("name", event.target.value)}
      />
    </Field>
  );
}

function BasicsStep(props: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  timezone?: string;
  minExchangeRounds: number;
  /** Editing rounds derived from the seeded tracks, when the event has them. */
  derivedRounds: number | null;
  /** The engine's refusal of a round length, at the field that causes it. */
  roundsProblem: string | null;
  /** MSW-206: the roster facts that the claim cap sentence needs. */
  people: number | null;
  tracks: number | null;
}) {
  return (
    <div className="wizard-grid">
      <NameField draft={props.draft} update={props.update} />
      <BasicsFields {...props} />
    </div>
  );
}

/**
 * R1 #4: the main choice of the event. The create path shows it second, right
 * after the name, never under Advanced.
 */
function ModeField({
  draft,
  update,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
}) {
  return (
    <fieldset className="choice-field">
      <legend className="field-label">How do tracks move?</legend>
      <div className="choice-row" role="radiogroup" aria-label="Event mode">
        {/* S14: native radios give one tab stop and arrow keys (WAI-ARIA). */}
        {(["Classic", "Queue"] as const).map((mode) => (
          <label
            key={mode}
            className={`choice-card ${draft.mode === mode ? "choice-card--active" : ""}`}
          >
            <input
              className="visually-hidden"
              type="radio"
              name="event-mode"
              data-field="event-mode"
              value={mode}
              checked={draft.mode === mode}
              onChange={() => {
                update("mode", mode);
                if (mode === "Queue" && draft.claimReminderHours === null) {
                  update("claimReminderHours", 6);
                }
              }}
            />
            <Icon name={mode === "Classic" ? "shuffle" : "calendar"} size={20} />
            <span>
              <strong>{mode === "Classic" ? "Rounds" : "Queue"}</strong>
              <small>
                {mode === "Classic"
                  ? "Rounds, groups, and one track per person each round."
                  : "A shared queue. People claim a track when they are ready."}
              </small>
            </span>
            {draft.mode === mode ? <Icon name="check" size={16} /> : null}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

/**
 * D-118: how the app answers a request for more time, and the one opt-in that
 * moves a track without the host (D-117). Both start at "ask me".
 */
function TurnRulesFields({
  draft,
  update,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
}) {
  const grace = draft.autoSkipGraceHours ?? null;
  return (
    <div className="form-grid" id="turn-rules">
      <Field
        label="More time"
        htmlFor="extension-policy"
        helpId="extension-policy-help"
        help={
          draft.extensionPolicy === "auto_first_six_hours"
            ? "A first request of up to 6 hours is approved at once. Longer or later requests ask you."
            : "Every request for more time asks you."
        }
      >
        <select
          id="extension-policy"
          data-field="extension-policy"
          className="input"
          aria-describedby="extension-policy-help"
          value={draft.extensionPolicy ?? "ask_host"}
          onChange={(event) =>
            update("extensionPolicy", event.target.value as EventDraft["extensionPolicy"])
          }
        >
          <option value="ask_host">Always ask me</option>
          <option value="auto_first_six_hours">Approve the first 6 hours at once</option>
        </select>
      </Field>
      <div className="field">
        <Toggle
          checked={grace !== null}
          onChange={(on) => update("autoSkipGraceHours", on ? 24 : null)}
          label="Skip a missed turn by itself"
          description="This is the only time the app moves a track without you."
        />
        {grace !== null ? (
          <Field
            label="Skip a missed turn after"
            htmlFor="auto-skip-hours"
            helpId="auto-skip-help"
            help="Hours after the deadline."
          >
            <div className="number-control">
              <input
                id="auto-skip-hours"
                data-field="auto-skip-hours"
                className="input"
                type="number"
                min={1}
                max={168}
                aria-describedby="auto-skip-help"
                value={grace}
                onChange={(event) =>
                  update("autoSkipGraceHours", Math.max(1, Number(event.target.value) || 1))
                }
              />
              <span>hours</span>
            </div>
          </Field>
        ) : null}
      </div>
    </div>
  );
}

/** Every setting except the name. The one-step create path puts it in Advanced. */
function BasicsFields({
  draft,
  update,
  timezone,
  minExchangeRounds,
  derivedRounds,
  roundsProblem,
  people,
  tracks,
  showMode = true,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  /** False where the page already shows the mode choice above. */
  showMode?: boolean;
  timezone?: string;
  minExchangeRounds: number;
  /** Editing rounds derived from the seeded tracks, when the event has them. */
  derivedRounds: number | null;
  /** The engine's refusal of a round length, at the field that causes it. */
  roundsProblem: string | null;
  people: number | null;
  tracks: number | null;
}) {
  const zone = timezone || draft.hostTimezone || "UTC";
  const reminderFailure = claimReminderFailure(draft);
  const releaseInvalid = releaseTimeInvalid(draft);
  const roundsErrorMessage = roundsFailure(draft, minExchangeRounds, derivedRounds);
  const claimCapError = claimCapFailure(draft);
  const expectedTracksError = expectedTracksFailure(draft);
  const claimWindowError = claimWindowFailure(draft);
  const roundWindowError = roundWindowFailure(draft);
  const fillInClaimWindowError = fillInClaimWindowFailure(draft);
  const fillInWindowError = fillInWindowFailure(draft);
  // The plan's minimum and the engine's refusal share the one field slot.
  const roundsMessage = roundsProblem ?? roundsErrorMessage;
  const reminderMode =
    draft.claimReminderHours === null
      ? "none"
      : draft.claimReminderHours === 6
        ? "6"
        : draft.claimReminderHours === 12
          ? "12"
          : "custom";
  return (
    <div className="wizard-grid">
      {showMode ? <ModeField draft={draft} update={update} /> : null}

      <div className="form-grid form-grid--pairs">
        {draft.mode !== "Queue" ? (
          <Field
            label="Maximum rounds (optional)"
            htmlFor="rounds"
            helpId="rounds-help"
            help={
              derivedRounds === null
                ? `Leave it empty and the rounds follow the number of people: one round per track. Enter 2 to ${roundsLimit(draft, null) + 1} to set a maximum.`
                : `Leave it empty for ${countOf(derivedRounds + 1, "round")}, one per track. Enter 2 to ${roundsLimit(draft, derivedRounds) + 1} to set a maximum.`
            }
          >
            <input
              id="rounds"
              data-field="rounds"
              aria-describedby={roundsMessage ? "rounds-help rounds-error" : "rounds-help"}
              aria-invalid={roundsMessage ? true : undefined}
              className="input"
              type="number"
              min={2}
              max={roundsLimit(draft, derivedRounds) + 1}
              value={draft.rounds === null ? "" : draft.rounds + 1}
              placeholder={
                derivedRounds === null ? "Follows the participants" : String(derivedRounds + 1)
              }
              onChange={(event) =>
                update("rounds", event.target.value ? Number(event.target.value) - 1 : null)
              }
            />
            {roundsMessage ? (
              <div className="field-error" id="rounds-error" role="alert">
                {roundsMessage}
              </div>
            ) : null}
          </Field>
        ) : null}
        {draft.mode !== "Queue" ? (
          <Field
            label="Participation"
            htmlFor="handoff-policy"
            helpId="handoff-policy-help"
            help={
              draft.handoffPolicy === "Strict"
                ? "If the most tracks one person edits is below the round count, the schedule cannot fill."
                : "Missing turns become gaps in the schedule."
            }
          >
            <select
              id="handoff-policy"
              data-field="handoff-policy"
              aria-describedby="handoff-policy-help"
              className="input"
              value={draft.handoffPolicy}
              onChange={(event) =>
                update("handoffPolicy", event.target.value as EventDraft["handoffPolicy"])
              }
            >
              <option value="Strict">{participationLabel.Strict}</option>
              <option value="Flexible">{participationLabel.Flexible}</option>
            </select>
          </Field>
        ) : null}
        <Field
          label="Schedule visibility"
          htmlFor="visibility"
          helpId="visibility-help"
          help={
            draft.scheduleVisibility === "Hidden"
              ? "Participants see only their own assignments. Group names and which group seeded a track stay hidden."
              : // D-114: the one setting without participant anonymity.
                "This turns off anonymity between participants: people can work out who made what."
          }
        >
          <select
            id="visibility"
            data-field="visibility"
            aria-describedby="visibility-help"
            className="input"
            value={draft.scheduleVisibility}
            onChange={(event) =>
              update("scheduleVisibility", event.target.value as EventDraft["scheduleVisibility"])
            }
          >
            <option value="Hidden">Own assignments only (recommended)</option>
            <option value="Open">Open schedule (not anonymous)</option>
          </select>
        </Field>
      </div>
      {draft.mode !== "Queue" ? (
        <fieldset className="choice-field">
          <legend className="field-label">Fill-ins</legend>
          <p className="field-help">
            A fill-in covers a track that no one can take. The bot checks eligibility again before
            each offer.
          </p>
          <div className="form-grid form-grid--pairs">
            <Field
              label="Fill-in flow"
              htmlFor="fill-in-flow"
              helpId="fill-in-flow-help"
              help={
                draft.fillInFlow === "host_appoints"
                  ? "You appoint one eligible person. A decline or an expiry opens a host decision."
                  : draft.fillInFlow === "auto_chain"
                    ? "The bot offers the track to ranked people, one at a time, for up to 3 offers. Tier 1 comes before tier 2."
                    : "You order a list. The bot offers the track down the list, one person at a time. The list has no size limit. Tier 1 still comes first; your order applies inside each tier."
              }
            >
              <select
                id="fill-in-flow"
                data-field="fill-in-flow"
                aria-describedby="fill-in-flow-help"
                className="input"
                value={draft.fillInFlow}
                onChange={(event) =>
                  update("fillInFlow", event.target.value as EventDraft["fillInFlow"])
                }
              >
                <option value="host_appoints">You appoint a person</option>
                <option value="auto_chain">Automatic chain</option>
                <option value="host_list">You order a list</option>
              </select>
            </Field>
          </div>
          {/* An appointment sets its own due time, so the windows apply only
              to the chain and the list. */}
          {draft.fillInFlow === "host_appoints" ? null : (
            <div className="form-grid">
              <Field
                label="Fill-in claim window"
                htmlFor="fill-in-claim-window"
                helpId="fill-in-claim-window-help"
                help="Hours to claim an offer before the bot moves to the next person."
              >
                <div className="number-control">
                  <input
                    id="fill-in-claim-window"
                    data-field="fill-in-claim-window"
                    aria-describedby={
                      fillInClaimWindowError
                        ? "fill-in-claim-window-help fill-in-claim-window-error"
                        : "fill-in-claim-window-help"
                    }
                    aria-invalid={fillInClaimWindowError ? true : undefined}
                    className="input"
                    type="number"
                    min={1}
                    max={48}
                    value={draft.fillInClaimWindowHours}
                    onChange={(event) =>
                      update("fillInClaimWindowHours", Number(event.target.value) || 6)
                    }
                  />
                  <span>hours</span>
                </div>
                {fillInClaimWindowError ? (
                  <div className="field-error" id="fill-in-claim-window-error" role="alert">
                    {fillInClaimWindowError}
                  </div>
                ) : null}
              </Field>
              <Field
                label="Fill-in edit window"
                htmlFor="fill-in-window"
                helpId="fill-in-window-help"
                help="Hours to edit after an offer is claimed."
              >
                <div className="number-control">
                  <input
                    id="fill-in-window"
                    data-field="fill-in-window"
                    aria-describedby={
                      fillInWindowError
                        ? "fill-in-window-help fill-in-window-error"
                        : "fill-in-window-help"
                    }
                    aria-invalid={fillInWindowError ? true : undefined}
                    className="input"
                    type="number"
                    min={1}
                    max={336}
                    value={draft.fillInWindowHours}
                    onChange={(event) =>
                      update("fillInWindowHours", Number(event.target.value) || 24)
                    }
                  />
                  <span>hours</span>
                </div>
                {fillInWindowError ? (
                  <div className="field-error" id="fill-in-window-error" role="alert">
                    {fillInWindowError}
                  </div>
                ) : null}
              </Field>
            </div>
          )}
        </fieldset>
      ) : null}
      <details className="advanced-settings">
        <summary>
          <Icon name="chevron-down" size={16} /> Advanced timing
        </summary>
        <p className="field-help">
          Keep the defaults for a normal event. Change these only when the group needs a different
          rhythm.
        </p>
        <div className="form-grid">
          {draft.mode === "Queue" ? (
            <Field
              label="Claim window"
              htmlFor="claim-window"
              helpId="claim-help"
              help="Time to accept an offer, in hours, before the track returns to the queue."
            >
              <div className="number-control">
                <input
                  id="claim-window"
                  data-field="claim-window"
                  aria-describedby={
                    claimWindowError ? "claim-help claim-window-error" : "claim-help"
                  }
                  aria-invalid={claimWindowError ? true : undefined}
                  className="input"
                  type="number"
                  min={1}
                  max={48}
                  value={draft.claimWindowHours}
                  onChange={(event) => update("claimWindowHours", Number(event.target.value) || 1)}
                />
                <span>hours</span>
              </div>
              {claimWindowError ? (
                <div className="field-error" id="claim-window-error" role="alert">
                  {claimWindowError}
                </div>
              ) : null}
            </Field>
          ) : null}
          <Field
            label={draft.mode === "Queue" ? "Edit window" : "Round window"}
            htmlFor="round-window"
            helpId="round-help"
            help={
              draft.mode === "Queue"
                ? "Hours to edit and submit after the person claims a track."
                : "Hours from when the round opens. The whole round shares one deadline, and everyone editing sees it."
            }
          >
            <div className="number-control">
              <input
                id="round-window"
                data-field="round-window"
                aria-describedby={roundWindowError ? "round-help round-window-error" : "round-help"}
                aria-invalid={roundWindowError ? true : undefined}
                className="input"
                type="number"
                min={12}
                max={336}
                value={draft.roundWindowHours}
                onChange={(event) => update("roundWindowHours", Number(event.target.value) || 12)}
              />
              <span>hours</span>
            </div>
            {roundWindowError ? (
              <div className="field-error" id="round-window-error" role="alert">
                {roundWindowError}
              </div>
            ) : null}
          </Field>
          {draft.mode !== "Queue" ? (
            // D-118: the last round can run longer, for the final mix.
            <Field
              label="Final round length"
              htmlFor="final-round-window"
              helpId="final-round-help"
              help="Hours for the last round. Leave it the same as the round window for equal rounds."
            >
              <div className="number-control">
                <input
                  id="final-round-window"
                  data-field="final-round-window"
                  aria-describedby="final-round-help"
                  className="input"
                  type="number"
                  min={12}
                  max={336}
                  value={draft.finalRoundWindowHours ?? draft.roundWindowHours}
                  onChange={(event) =>
                    update("finalRoundWindowHours", Number(event.target.value) || 12)
                  }
                />
                <span>hours</span>
              </div>
            </Field>
          ) : null}
        </div>
        <TurnRulesFields draft={draft} update={update} />
      </details>
      {draft.mode === "Queue" ? (
        <div className="form-grid" id="queue-settings">
          <Field
            label="Expected tracks"
            htmlFor="queue-songs"
            helpId="queue-songs-help"
            help="The planned number of seeded tracks. One track per seeded participant. The queue starts only when this number is reached. Enter 1 to 1000."
          >
            <input
              id="queue-songs"
              data-field="queue-songs"
              className="input"
              type="number"
              min={1}
              max={1000}
              aria-describedby={
                expectedTracksError ? "queue-songs-help queue-songs-error" : "queue-songs-help"
              }
              aria-invalid={expectedTracksError ? true : undefined}
              value={draft.queueExpectedSongs ?? ""}
              placeholder="From the seeded tracks"
              onChange={(event) =>
                update("queueExpectedSongs", event.target.value ? Number(event.target.value) : null)
              }
            />
            {expectedTracksError ? (
              <div className="field-error" id="queue-songs-error" role="alert">
                {expectedTracksError}
              </div>
            ) : null}
          </Field>
          <Field
            label="Claim cap"
            htmlFor="queue-claims"
            helpId="queue-claims-help"
            help={`${
              claimCapError
                ? "The claim cap is the most tracks that one person edits."
                : claimCapSentence({
                    cap: draft.queueClaimsPerParticipant,
                    people,
                    tracks: draft.queueExpectedSongs ?? tracks,
                  })
            } Enter 1 to 40.`}
          >
            <input
              id="queue-claims"
              data-field="queue-claims"
              className="input"
              type="number"
              min={1}
              max={40}
              aria-describedby={
                claimCapError ? "queue-claims-help queue-claims-error" : "queue-claims-help"
              }
              aria-invalid={claimCapError ? true : undefined}
              value={draft.queueClaimsPerParticipant ?? ""}
              placeholder="From the participants"
              onChange={(event) =>
                update(
                  "queueClaimsPerParticipant",
                  event.target.value ? Number(event.target.value) : null,
                )
              }
            />
            {claimCapError ? (
              <div className="field-error" id="queue-claims-error" role="alert">
                {claimCapError}
              </div>
            ) : null}
          </Field>
          <Field
            label="Release time"
            htmlFor="queue-release"
            helpId="queue-release-help"
            help={`The first daily batch starts at this time in ${zone}. The second batch follows two hours later. The release keeps this wall-clock time across a daylight-saving change.`}
          >
            {/* A text field keeps the 24-hour form that every other host
                time uses; the browser time control shows AM/PM in some
                locales and then two formats sit on one screen. */}
            <input
              id="queue-release"
              data-field="queue-release"
              className="input"
              type="text"
              inputMode="numeric"
              pattern="[0-2][0-9]:[0-5][0-9]"
              maxLength={5}
              placeholder="18:00"
              aria-invalid={releaseInvalid ? true : undefined}
              aria-describedby={
                releaseInvalid ? "queue-release-help queue-release-error" : "queue-release-help"
              }
              value={draft.queueReleaseTime}
              onChange={(event) => update("queueReleaseTime", event.target.value)}
            />
            {releaseInvalid ? (
              <div className="field-error" id="queue-release-error" role="alert">
                {RELEASE_FAILURE}
              </div>
            ) : null}
          </Field>
          {/* D-117/D-118: late tracks and expiry are fixed behaviour, so the
              host reads one line instead of three controls. */}
          <p className="field-help" id="queue-fixed-rules">
            A late first track waits for your approval until you close joining. An expired offer
            goes back to the queue, you get a card, and the same person gets it again only as a last
            resort.
          </p>
          <Field
            label="Claim reminder"
            htmlFor="queue-claim-reminder"
            helpId="queue-claim-reminder-help"
            help={`The bot sends one reminder to the person editing before the claim window ends. Choose 6 or 12 hours after the offer, or enter a custom time.`}
          >
            <select
              id="queue-claim-reminder"
              data-field="queue-claim-reminder"
              className="input"
              aria-describedby={
                reminderFailure
                  ? "queue-claim-reminder-help queue-claim-reminder-error"
                  : "queue-claim-reminder-help"
              }
              aria-invalid={reminderFailure ? true : undefined}
              value={reminderMode}
              onChange={(event) => {
                const value = event.target.value;
                update(
                  "claimReminderHours",
                  value === "none"
                    ? null
                    : value === "6"
                      ? 6
                      : value === "12"
                        ? 12
                        : draft.claimReminderHours && ![6, 12].includes(draft.claimReminderHours)
                          ? draft.claimReminderHours
                          : 18,
                );
              }}
            >
              <option value="6">6 hours after the offer</option>
              <option value="12">12 hours after the offer</option>
              <option value="none">No reminder</option>
              <option value="custom">Custom hours</option>
            </select>
            {reminderMode === "custom" ? (
              <div className="number-control">
                <input
                  id="queue-claim-reminder-custom"
                  data-field="queue-claim-reminder-custom"
                  aria-label="Custom claim reminder hours"
                  aria-describedby={reminderFailure ? "queue-claim-reminder-error" : undefined}
                  aria-invalid={reminderFailure ? true : undefined}
                  className="input"
                  type="number"
                  min={1}
                  max={draft.claimWindowHours - 1}
                  value={draft.claimReminderHours ?? 18}
                  onChange={(event) =>
                    update("claimReminderHours", Number(event.target.value) || 1)
                  }
                />
                <span>hours</span>
              </div>
            ) : null}
            {reminderFailure ? (
              <div className="field-error" id="queue-claim-reminder-error" role="alert">
                {reminderFailure}
              </div>
            ) : null}
          </Field>
        </div>
      ) : null}
    </div>
  );
}

/**
 * The default create path: a name, the size chips, the derived shape, and one
 * Advanced disclosure. The first action works without opening Advanced
 * (MSW-164).
 */
function CreateStartStep({
  draft,
  update,
  timezone,
  minExchangeRounds,
  derivedRounds,
  roundsProblem,
  people,
  tracks,
  maxMib,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  timezone?: string;
  minExchangeRounds: number;
  derivedRounds: number | null;
  roundsProblem: string | null;
  people: number | null;
  tracks: number | null;
  maxMib: number;
}) {
  const shapeFailure =
    roundsProblem ??
    roundsFailure(draft, minExchangeRounds, derivedRounds) ??
    claimCapFailure(draft) ??
    expectedTracksFailure(draft) ??
    groupsFailure(draft) ??
    timingFailure(draft) ??
    claimReminderFailure(draft) ??
    (releaseTimeInvalid(draft) ? RELEASE_FAILURE : null);
  const shapeError = shapeFailure !== null;

  return (
    <div className="wizard-grid">
      <NameField draft={draft} update={update} />

      <ModeField draft={draft} update={update} />

      <p className="field-help" aria-live="polite" id="event-shape">
        {shapeFailure ? "Fix the field marked in Advanced." : shapeSummary(draft)}
      </p>

      <details className="advanced-settings" open={shapeError || undefined}>
        <summary>
          <Icon name="chevron-down" size={16} /> Advanced
        </summary>
        <p className="field-help">
          Keep the defaults for a normal event. Open this to change the rounds, the pack, the
          groups, and the timing.
        </p>
        <BasicsFields
          draft={draft}
          update={update}
          showMode={false}
          timezone={timezone}
          minExchangeRounds={minExchangeRounds}
          derivedRounds={derivedRounds}
          roundsProblem={roundsProblem}
          people={people}
          tracks={tracks}
        />
        <h3>Starter pack and files</h3>
        <FilesStep maxMib={maxMib} />
        <h3>Groups</h3>
        {draft.mode === "Queue" ? (
          <p className="field-help">
            The queue has no rounds and no groups. The claim window, edit window, expected tracks,
            claim cap, and release time are above.
          </p>
        ) : (
          <GroupsStep draft={draft} update={update} />
        )}
      </details>
    </div>
  );
}

function FilesStep({ maxMib }: { maxMib: number }) {
  return (
    <div className="wizard-grid">
      {/* D-117: pack or no pack. An upload on mission control means a pack;
          no upload means none, and Round 1 never waits for one. */}
      <p className="field-help" id="pack-help">
        A starter pack is optional. Upload one on mission control before Round 1 opens, or skip it
        and people start from nothing.
      </p>
      <p className="field-help">
        The app takes the default formats: {DEFAULT_FORMATS.map((item) => `.${item}`).join(", ")}.
      </p>

      <div className="fact-row">
        <span>
          <Icon name="shield" size={18} />
          The app removes hidden file data and checks that the audio plays the same.
        </span>
        <span className="card__meta">Up to {maxMib} MB per file</span>
      </div>
      {/* D-121: a link download is a request from the host computer. */}
      <p className="field-help">
        People can send a file link instead of a file. The app then downloads it, so the link's
        server sees this computer's IP address.
      </p>
    </div>
  );
}

/**
 * The rounds between group rotations, as swap-core `default_cadence` computes
 * it: about a quarter of the rounds, kept to 3..5 phases.
 */
export function defaultCadence(rounds: number): number {
  const MIN_PHASES = 3;
  const MAX_PHASES = 5;
  if (rounds <= 1) {
    return 1;
  }
  let cadence = Math.min(Math.max(Math.floor((rounds + 2) / 4), 1), rounds);
  if (Math.ceil(rounds / cadence) > MAX_PHASES) {
    cadence = Math.max(Math.ceil(rounds / MAX_PHASES), 1);
  }
  if (Math.ceil(rounds / cadence) < MIN_PHASES) {
    cadence = 1;
  }
  return cadence;
}

function GroupsStep({
  draft,
  update,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
}) {
  const cadenceRounds = draft.rounds ? defaultCadence(draft.rounds) : null;
  const groupCountError = groupCountFailure(draft);
  const groupSizeError = groupSizeFailure(draft);
  return (
    <div className="wizard-grid">
      {/* D-115: one sentence on why groups exist, where they first appear. */}
      <p className="field-help" id="groups-why">
        Groups keep each track inside a smaller circle, so a track does not pass to everyone.
      </p>
      <div className="form-grid">
        <Field
          label="Group suggestion"
          htmlFor="group-mode"
          helpId="group-mode-help"
          help={
            draft.groupMode === "Manual"
              ? "Set the group count and size yourself. Groups of 5 to 12 people work best."
              : draft.groupMode === "Single group"
                ? "Single group uses everyone. Choose Manual to override the shape."
                : "The planner sets the group count and size from the participants. Choose Manual to override."
          }
        >
          <select
            id="group-mode"
            data-field="group-mode"
            aria-describedby="group-mode-help"
            className="input"
            value={draft.groupMode}
            onChange={(event) => update("groupMode", event.target.value as EventDraft["groupMode"])}
          >
            <option value="Lookup">From the participants</option>
            <option value="Single group">Single group</option>
            <option value="Manual">Manual</option>
          </select>
        </Field>
        <Field
          label="Rotation"
          htmlFor="rotation"
          helpId="rotation-help"
          help={rotationHelp[draft.rotation]}
        >
          <select
            id="rotation"
            data-field="rotation"
            aria-describedby="rotation-help"
            className="input"
            value={draft.rotation}
            onChange={(event) => update("rotation", event.target.value as EventDraft["rotation"])}
          >
            <option value="Participants">People move</option>
            <option value="Track pools">Tracks move</option>
            <option value="Merge/re-split">New groups</option>
          </select>
        </Field>
        <Field
          label="Groups"
          htmlFor="group-count"
          help={
            draft.groupMode === "Manual"
              ? "Between 1 and 4 groups."
              : draft.groupMode === "Single group"
                ? "Fixed at one group."
                : "Set from the participants."
          }
          helpId="group-count-help"
        >
          <input
            id="group-count"
            data-field="group-count"
            aria-describedby={
              groupCountError ? "group-count-help group-count-error" : "group-count-help"
            }
            aria-invalid={groupCountError ? true : undefined}
            className="input"
            type="number"
            min={1}
            max={4}
            disabled={draft.groupMode !== "Manual"}
            value={draft.groupMode === "Manual" ? draft.groupCount : ""}
            placeholder={draft.groupMode === "Single group" ? "1" : "From the participants"}
            onChange={(event) => update("groupCount", Number(event.target.value) || 1)}
          />
          {groupCountError ? (
            <div className="field-error" id="group-count-error" role="alert">
              {groupCountError}
            </div>
          ) : null}
        </Field>
        <Field
          label="People per group"
          htmlFor="group-size"
          helpId="group-size-help"
          help={
            draft.groupMode === "Manual"
              ? "Between 2 and 20 people. Groups of 5 to 12 people work best."
              : draft.groupMode === "Single group"
                ? "All people."
                : "Set from the participants."
          }
        >
          <input
            id="group-size"
            data-field="group-size"
            aria-describedby={
              groupSizeError ? "group-size-help group-size-error" : "group-size-help"
            }
            aria-invalid={groupSizeError ? true : undefined}
            className="input"
            type="number"
            min={2}
            max={20}
            disabled={draft.groupMode !== "Manual"}
            value={draft.groupMode === "Manual" ? draft.groupSize : ""}
            placeholder={
              draft.groupMode === "Single group" ? "All people" : "From the participants"
            }
            onChange={(event) => update("groupSize", Number(event.target.value) || 2)}
          />
          {groupSizeError ? (
            <div className="field-error" id="group-size-error" role="alert">
              {groupSizeError}
            </div>
          ) : null}
        </Field>
        {/* D-118: groups swap every K rounds; there is no other cadence. */}
        <p className="field-help" id="cadence-help">
          {cadenceRounds === null
            ? "Groups swap every few rounds. The round count sets how often."
            : `Groups swap every ${cadenceRounds === 1 ? "round" : `${cadenceRounds} rounds`}.`}
        </p>
      </div>

      <div className="note-card">
        <span className="note-card__icon">
          <Icon name="users" size={20} />
        </span>
        <div>
          <h3>Groups are hidden from participants</h3>
          <p>
            Participants see their current assignment and their own turns. They never see a group
            name or another group.
          </p>
        </div>
      </div>

      {draft.groupMode === "Manual" && draft.groupSize < 5 ? (
        <p className="banner banner--warn">
          <Icon name="alert" size={16} /> A group of {draft.groupSize} is below the soft minimum of
          5. The planner warns but does not block the plan.
        </p>
      ) : null}
      {draft.groupMode === "Manual" && draft.groupSize > 12 ? (
        <p className="banner banner--warn">
          <Icon name="alert" size={16} /> A group of {draft.groupSize} is above the soft maximum of
          12. The planner warns but does not block the plan.
        </p>
      ) : null}
    </div>
  );
}

/** S8: what each rotation does when the groups swap, in one line. */
const rotationHelp: Record<EventDraft["rotation"], string> = {
  Participants: "When the groups swap, participants move to another group. The tracks stay.",
  "Track pools": "When the groups swap, the tracks move to another group. The participants stay.",
  "Merge/re-split": "When the groups swap, the app mixes everyone into new groups.",
};

const participationLabel: Record<EventDraft["handoffPolicy"], string> = {
  Strict: "Everyone edits every round",
  Flexible: "Each person edits up to their claim cap",
};

const fillInFlowLabel: Record<EventDraft["fillInFlow"], string> = {
  host_appoints: "You appoint a person; each appointment sets its own due time",
  auto_chain: "Automatic chain",
  host_list: "You order a list",
};

/** One wizard step on the review page, with one Edit back to that step. */
function ReviewSection({
  title,
  step,
  onEdit,
  children,
}: {
  title: string;
  step: number;
  onEdit?: (step: number) => void;
  children: ReactNode;
}) {
  return (
    <section className="review-section" aria-label={title}>
      <div className="review-section__head">
        <h3>{title}</h3>
        {onEdit ? (
          <button
            type="button"
            className="link-button"
            aria-label={`Edit ${title}`}
            onClick={() => onEdit(step)}
          >
            Edit
            <Icon name="chevron-right" size={14} />
          </button>
        ) : null}
      </div>
      <dl className="review-grid">{children}</dl>
    </section>
  );
}

function ReviewRow({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

function channelLabel(name: string): string {
  return name.startsWith("#") ? name : `#${name}`;
}

function ReadinessItem({
  state,
  label,
  value,
  action,
  onAction,
}: {
  state: "ready" | "note" | "blocked";
  label: string;
  value: string;
  action?: string;
  onAction: (label: string) => void;
}) {
  return (
    <li className={`readiness-item readiness-item--${state}`}>
      <Icon
        name={state === "ready" ? "check" : state === "blocked" ? "alert" : "clock"}
        size={18}
      />
      <span className="readiness-item__copy">
        <strong>{label}</strong>
        <span>{value}</span>
      </span>
      {action ? (
        <button type="button" className="link-button" onClick={() => onAction(action)}>
          {action}
        </button>
      ) : null}
    </li>
  );
}

/**
 * The bot, its server and channels, and the pack. The bot and channels block
 * the primary action; the pack upload starts a round, which happens after the
 * event exists.
 */
function ReadinessCheck({
  readiness,
  draft,
  eventExists,
  event = null,
  onAction,
}: {
  readiness: SetupReadiness | null;
  draft: EventDraft;
  eventExists: boolean;
  /** The saved event, so a Draft can say that people can already join. */
  event?: EventSummary | null;
  onAction: (label: string) => void;
}) {
  const botReady = readiness?.botConfigured === true;
  const channelsReady =
    readiness !== null &&
    Boolean(readiness.server && readiness.announcementChannel && readiness.revealChannel);
  // D-117: a pack is optional. It never blocks Round 1.
  const packReady = readiness?.packUploaded === true;
  return (
    <section className="readiness" aria-labelledby="readiness-title">
      <div className="review-section__head">
        <h3 id="readiness-title">Readiness check</h3>
      </div>
      <ul className="readiness-list" aria-label="Readiness check">
        <ReadinessItem
          state={botReady ? "ready" : "blocked"}
          label="Bot"
          value={botReady ? "Connected" : "No bot key"}
          action={botReady ? undefined : "Connect the bot"}
          onAction={onAction}
        />
        <ReadinessItem
          state={channelsReady ? "ready" : "blocked"}
          label="Server and channels"
          value={
            channelsReady
              ? `${readiness!.server} · ${channelLabel(
                  readiness!.announcementChannel!,
                )} · ${channelLabel(readiness!.revealChannel!)}`
              : "No server or channels chosen"
          }
          action={channelsReady ? undefined : "Choose the server and channels"}
          onAction={onAction}
        />
        <ReadinessItem
          state={packReady ? "ready" : "note"}
          label="Starter pack"
          value={
            packReady
              ? "Uploaded."
              : eventExists
                ? draft.mode === "Queue"
                  ? "Optional. Upload it before you open joining, or people start from nothing."
                  : "Optional. Upload it before you open Round 1, or people start from nothing."
                : "Optional. You can add it after you create the event."
          }
          // R1 #14: the link names the action and opens the upload itself.
          action={!packReady && eventExists ? "Upload the starter pack" : undefined}
          onAction={onAction}
        />
        {event?.stage === "Setup" ? (
          <ReadinessItem
            state="note"
            label="Joining"
            value={earlySignupLine({ ...event, mode: draft.mode })}
            action="Post the join message"
            onAction={onAction}
          />
        ) : null}
      </ul>
    </section>
  );
}

/**
 * The one consequence summary on the create path. It says what will happen;
 * the fields are one disclosure away (MSW-164).
 */
function CreateReviewStep({
  data,
  draft,
  readiness,
  onEdit,
  onAction,
  onStatusPost,
}: {
  data: SetupData;
  draft: EventDraft;
  readiness: SetupReadiness | null;
  onEdit: (step: number) => void;
  onAction: (label: string) => void;
  onStatusPost: (statusPost: boolean) => void;
}) {
  const editing = draft.rounds;
  const cap = draft.queueClaimsPerParticipant ?? editing;
  const derivedRounds = data.event && data.event.tracks > 1 ? data.event.tracks - 1 : null;
  const roundsErrorMessage = roundsFailure(draft, data.minExchangeRounds, derivedRounds);
  const claimCapError = claimCapFailure(draft);
  return (
    <div className="wizard-grid">
      {/* The name is the one value the host typed on the first step, so the
          review repeats it with one Edit back. */}
      <ReviewSection title="Event name" step={0} onEdit={onEdit}>
        <ReviewRow label="Name" value={draft.name.trim() || "No name yet"} />
      </ReviewSection>
      <ReviewSection title="What will happen" step={0}>
        <ReviewRow
          label="Rounds"
          value={
            roundsErrorMessage
              ? roundsErrorMessage
              : draft.mode === "Queue"
                ? "No rounds. A shared queue."
                : editing === null
                  ? "One per track, set when you close joining"
                  : `Up to ${countOf(editing + 1, "round")}`
          }
        />
        <ReviewRow
          label={draft.mode === "Queue" ? "Joining" : "Round 1"}
          value="Each person sends one first track. A late first track waits for you to accept it."
        />
        <ReviewRow
          label="Claim cap"
          value={
            claimCapError
              ? claimCapError
              : cap === null
                ? "Set from the seeded tracks"
                : claimCapSentence({
                    cap,
                    people: data.event?.participants ?? null,
                    tracks: draft.queueExpectedSongs ?? data.event?.tracks ?? null,
                  })
          }
        />
        <ReviewRow
          label="Starter pack"
          value="Optional. Upload one on mission control after you create the event."
        />
        <ReviewRow label="Lock" value={LOCK_SENTENCE} />
        <ReviewRow
          label={draft.mode === "Queue" ? "Edit window" : "Round window"}
          value={`${draft.roundWindowHours} hours`}
        />
        {draft.mode === "Queue" ? null : (
          <ReviewRow
            label="Final round"
            value={`${draft.finalRoundWindowHours ?? draft.roundWindowHours} hours`}
          />
        )}
      </ReviewSection>
      <section className="review-section" aria-label="Announcement">
        <div className="review-section__head">
          <h3>Announcement</h3>
        </div>
        {data.locked ? (
          <dl className="review-grid">
            <ReviewRow
              label="Status post"
              value={
                draft.statusPost ? "On. The setting is locked." : "Off. The setting is locked."
              }
            />
          </dl>
        ) : (
          <StatusPostToggle checked={draft.statusPost} onChange={onStatusPost} />
        )}
      </section>
      <ReadinessCheck
        readiness={readiness}
        draft={draft}
        eventExists={data.event !== null}
        event={data.event}
        onAction={onAction}
      />
      <ReviewExtras data={data} draft={draft} />
    </div>
  );
}

/** The warnings and the join preview that both review paths share. */
function ReviewExtras({ data, draft }: { data: SetupData; draft: EventDraft }) {
  // D-117: one pack kind, so one preview of the pack message.
  const packPreview = data.packPreview ?? null;
  return (
    <>
      <div className="warnings">
        {data.warnings.map((warning) => (
          <div className={`warning warning--${warning.tone}`} key={warning.id}>
            <Icon
              name={
                warning.tone === "danger" ? "alert" : warning.tone === "warn" ? "clock" : "check"
              }
              size={18}
            />
            <div>
              <span className="visually-hidden">
                {warning.tone === "danger"
                  ? "Danger: "
                  : warning.tone === "warn"
                    ? "Warning: "
                    : "Note: "}
              </span>
              <strong>{warning.title}</strong>
              <p>{warning.detail}</p>
            </div>
          </div>
        ))}
      </div>

      <details className="advanced-settings review-preview">
        <summary>Preview the join message</summary>
        <JoinInstructions
          formats={data.formats}
          maxMib={data.maxFileMib}
          preview
          headingLevel={3}
          openSchedule={draft.scheduleVisibility === "Open"}
          exchangeRounds={draft.rounds ?? 0}
          handoffPolicy={draft.handoffPolicy}
          mode={draft.mode}
          hasPack={data.event?.hasPack ?? false}
        />
      </details>

      {packPreview ? (
        <details className="advanced-settings review-preview">
          <summary>{messages.pack.preview}</summary>
          <p className="field-help">{messages.pack.previewDetail}</p>
          <pre tabIndex={0}>{packPreview}</pre>
        </details>
      ) : null}
    </>
  );
}

function ReviewStep({
  data,
  draft,
  timezone,
  readiness,
  onEdit,
  onAction,
  onStatusPost,
  showReadiness = true,
  hideRoundWindow = false,
  hideFinalRound = false,
}: {
  data: SetupData;
  draft: EventDraft;
  timezone?: string;
  readiness: SetupReadiness | null;
  onEdit?: (step: number) => void;
  onAction: (label: string) => void;
  onStatusPost: (statusPost: boolean) => void;
  /** The locked page already knows the bot and channels; keep the rows out. */
  showReadiness?: boolean;
  /** The change card owns the window when the host can still change it. */
  hideRoundWindow?: boolean;
  /** The locked setup edits the final round length in its own field. */
  hideFinalRound?: boolean;
}) {
  const reminderFailure = claimReminderFailure(draft);
  const releaseInvalid = releaseTimeInvalid(draft);
  // The same derived count the Basics field prefills.
  const derivedRounds = data.event && data.event.tracks > 1 ? data.event.tracks - 1 : null;
  const roundsErrorMessage = roundsFailure(draft, data.minExchangeRounds, derivedRounds);
  const claimCapError = claimCapFailure(draft);
  const expectedTracksError = expectedTracksFailure(draft);
  const claimWindowError = claimWindowFailure(draft);
  const roundWindowError = roundWindowFailure(draft);
  const fillInClaimWindowError = fillInClaimWindowFailure(draft);
  const fillInWindowError = fillInWindowFailure(draft);
  const groupCountError = groupCountFailure(draft);
  const groupSizeError = groupSizeFailure(draft);
  const shownRounds = draft.rounds ?? derivedRounds;
  return (
    <div className="wizard-grid">
      {showReadiness ? (
        <ReadinessCheck
          readiness={readiness}
          draft={draft}
          eventExists={data.event !== null}
          event={data.event}
          onAction={onAction}
        />
      ) : null}
      {/* One section per wizard step; the labels match the step's fields,
          and one Edit jumps back to that step. */}
      <ReviewSection title="Basics" step={0} onEdit={onEdit}>
        <ReviewRow label="Event name" value={draft.name || "No name yet"} />
        <ReviewRow label="Event mode" value={draft.mode === "Queue" ? "Queue" : "Rounds"} />
        {draft.mode !== "Queue" ? (
          <>
            <ReviewRow
              label="Rounds"
              value={
                roundsErrorMessage
                  ? roundsErrorMessage
                  : (shownRounds
                      ? draft.rounds === null
                        ? `${countOf(shownRounds + 1, "round")}, one per track`
                        : `Up to ${countOf(shownRounds + 1, "round")}`
                      : "One per track, set when you close joining") +
                    (shownRounds && shownRounds > 20 && draft.handoffPolicy === "Strict"
                      ? ". When everyone edits every round, the limit is 20. Let each person edit up to their claim cap for a longer event."
                      : "")
              }
            />
          </>
        ) : null}
        {hideRoundWindow && draft.mode !== "Queue" ? null : (
          <ReviewRow
            label={draft.mode === "Queue" ? "Claim window" : "Round window"}
            value={
              claimWindowError
                ? claimWindowError
                : draft.mode === "Queue"
                  ? `${draft.claimWindowHours} hours`
                  : `${draft.roundWindowHours} hours from when the round opens`
            }
          />
        )}
        {draft.mode === "Queue" || hideFinalRound ? null : (
          <ReviewRow
            label="Final round"
            value={`${draft.finalRoundWindowHours ?? draft.roundWindowHours} hours`}
          />
        )}
        {draft.mode === "Queue" && !hideRoundWindow ? (
          <ReviewRow
            label="Edit window"
            value={roundWindowError ?? `${draft.roundWindowHours} hours`}
          />
        ) : null}
        {draft.mode !== "Queue" ? (
          <>
            <ReviewRow label="Participation" value={participationLabel[draft.handoffPolicy]} />
            <ReviewRow label="Fill-in flow" value={fillInFlowLabel[draft.fillInFlow]} />
            {draft.fillInFlow === "host_appoints" ? null : (
              <>
                <ReviewRow
                  label="Fill-in claim window"
                  value={fillInClaimWindowError ?? `${draft.fillInClaimWindowHours} hours`}
                />
                <ReviewRow
                  label="Fill-in edit window"
                  value={fillInWindowError ?? `${draft.fillInWindowHours} hours`}
                />
              </>
            )}
          </>
        ) : (
          <>
            <ReviewRow
              label="Expected tracks"
              value={
                expectedTracksError ??
                (draft.queueExpectedSongs === null
                  ? "From the seeded tracks"
                  : countOf(draft.queueExpectedSongs, "expected track"))
              }
            />
            <ReviewRow
              label="Claim cap"
              value={
                claimCapError ??
                (draft.queueClaimsPerParticipant
                  ? claimCapSentence({
                      cap: draft.queueClaimsPerParticipant,
                      people: data.event?.participants ?? null,
                      tracks: draft.queueExpectedSongs ?? data.event?.tracks ?? null,
                    })
                  : "From the seeded tracks")
              }
            />
            <ReviewRow
              label="Release time"
              value={
                releaseInvalid
                  ? RELEASE_FAILURE
                  : `${draft.queueReleaseTime} ${timezone || draft.hostTimezone}, two batches`
              }
            />
            <ReviewRow
              label="Claim reminder"
              value={
                reminderFailure ??
                (draft.claimReminderHours === null
                  ? "No reminder"
                  : `${draft.claimReminderHours} hours after the offer`)
              }
            />
          </>
        )}
        <ReviewRow
          label="Schedule visibility"
          value={
            draft.scheduleVisibility === "Open"
              ? "Open: not anonymous between participants"
              : "Own assignments only"
          }
        />
      </ReviewSection>
      <section className="review-section" aria-label="Announcement">
        <div className="review-section__head">
          <h3>Announcement</h3>
        </div>
        {data.locked ? (
          <dl className="review-grid">
            <ReviewRow
              label="Status post"
              value={
                draft.statusPost ? "On. The setting is locked." : "Off. The setting is locked."
              }
            />
          </dl>
        ) : (
          <StatusPostToggle checked={draft.statusPost} onChange={onStatusPost} />
        )}
      </section>
      <ReviewSection title="Starter pack" step={1} onEdit={onEdit}>
        <ReviewRow
          label="Starter pack"
          value={
            data.event?.hasPack
              ? "Yes. The pack is on mission control."
              : "None yet. Upload one on mission control before Round 1 opens."
          }
        />
      </ReviewSection>
      {draft.mode !== "Queue" ? (
        <ReviewSection title="Groups" step={2} onEdit={onEdit}>
          <ReviewRow
            label="Groups"
            value={
              groupCountError ??
              groupSizeError ??
              (draft.groupMode === "Lookup"
                ? "From the participants"
                : draft.groupMode === "Single group"
                  ? "Single group"
                  : `${draft.groupCount} groups of ${draft.groupSize}`)
            }
          />
        </ReviewSection>
      ) : null}

      <ReviewExtras data={data} draft={draft} />
    </div>
  );
}

export function SetupSkeleton() {
  return (
    <div className="view" role="status" aria-busy="true" aria-label="Loading event setup">
      <span className="visually-hidden">Loading event setup</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="100px" height={12} />
          <Skeleton width="420px" height={44} className="skeleton--title" />
          <Skeleton width="min(100%, 560px)" height={16} />
        </div>
      </div>
      <div className="wizard-steps">
        {Array.from({ length: 4 }, (_, index) => (
          <Skeleton key={index} width="100%" height={64} />
        ))}
      </div>
      <section className="card wizard-card">
        <Skeleton width="180px" height={24} />
        <div className="skeleton-stack">
          <Skeleton width="100%" height={44} />
          <Skeleton width="100%" height={44} />
          <Skeleton width="70%" height={44} />
        </div>
      </section>
    </div>
  );
}
