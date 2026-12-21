import { useEffect, useRef, useState, type ReactNode } from "react";
import type { EventDraft, EventSummary, SetupData, SetupReadiness } from "../types";
import type { BotState } from "../botState";
import { Button, Field, PageHeader, Skeleton, Toggle } from "../components";
import { Icon } from "../icons";
import { JoinInstructions } from "./JoinInstructions";
import { closeVerb, earlySignupLine } from "./mission/phase";
import { claimCapSentence } from "../components/claimCap";
import { StatusPostToggle } from "../StatusPostToggle";
import { countOf, messages } from "../i18n";

/**
 * D-122: one page for create and edit. The name and the shape come first,
 * the rest is in Advanced; then one review. A locked event shows the same
 * page with the locked fields read-only.
 */
export function createSteps(editing = false) {
  return [
    {
      id: "start",
      label: editing ? "Event settings" : "Name the event",
      detail: "Name and size",
    },
    { id: "review", label: "Review", detail: editing ? "Check and save" : "Check and create" },
  ];
}

/** The formats an event without a starter pack takes (D-087). */
const DEFAULT_FORMATS = ["it", "mptm", "xm", "mod", "s3m", "mtm", "669", "wav", "flac", "mp3"];

const NAME_FAILURE = "Add an event name to continue.";
/**
 * S9: the engine locks the settings at the close step. D-122: rounds mode
 * closes Round 1; the queue closes joining.
 */
function lockSentence(mode: EventDraft["mode"], queueStarted = false): string {
  if (mode === "Queue") {
    return queueStarted
      ? "The queue has started, so the claim window and the edit window stay. You can still change the extension rule and auto-skip."
      : `The settings lock when you ${closeVerb({ mode })}. After that you can still change the claim and edit windows, the extension rule, and auto-skip. Both windows lock when you start the queue.`;
  }
  return `The settings lock when you ${closeVerb({ mode })}. After that you can still change the round lengths, the extension rule, and auto-skip.`;
}

/** What the engine lets the host change on a locked event (MSW-202). */
type SetupLock = {
  data: SetupData;
  editable: Set<string>;
  /** A round length outside the phase chain's bound (MSW-276). */
  lengthFailure: string | null;
};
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
    : "The round count follows the number of people. Each person picks how many tracks to edit.";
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

function shownNumber(value: number | null, offset: number, fallback?: number): string {
  if (value !== null) {
    return String(value + offset);
  }
  return fallback === undefined ? "" : String(fallback);
}

/**
 * A number field that keeps the text the host typed (MSW-276, UI review).
 * The browser gives an empty string while the host clears a field, so the
 * draft must never be rebuilt from `Number("") || default`. An empty field
 * stays empty until it loses focus. The value commits when it parses, and a
 * range clamps only on blur; typing never rewrites the text under the cursor.
 */
function NumberInput({
  id,
  value,
  onChange,
  min,
  max,
  field,
  optional = false,
  offset = 0,
  fallback,
  disabled = false,
  className = "input",
  placeholder,
  describedBy,
  invalid = false,
  ariaLabel,
}: {
  id: string;
  value: number | null;
  onChange: (next: number | null) => void;
  min: number;
  max: number;
  /** The stable data-field name, for scripts and design evidence. */
  field?: string;
  /** True when the field can be empty and means null. */
  optional?: boolean;
  /** Added to the stored value to show it: the rounds field counts Round 1. */
  offset?: number;
  /** A value to show while the stored value is null: the round window. */
  fallback?: number;
  disabled?: boolean;
  className?: string;
  placeholder?: string;
  describedBy?: string;
  invalid?: boolean;
  ariaLabel?: string;
}) {
  const [text, setText] = useState(() => shownNumber(value, offset, fallback));
  const focused = useRef(false);

  useEffect(() => {
    if (focused.current) {
      return;
    }
    setText(shownNumber(value, offset, fallback));
  }, [value, offset, fallback]);

  function commit(raw: string) {
    const trimmed = raw.trim();
    if (trimmed === "") {
      if (optional) {
        onChange(null);
      }
      return;
    }
    const parsed = Number(trimmed);
    if (Number.isFinite(parsed)) {
      onChange(parsed - offset);
    }
  }

  function blur() {
    focused.current = false;
    const trimmed = text.trim();
    const parsed = trimmed === "" ? null : Number(trimmed);
    if (parsed === null || !Number.isFinite(parsed)) {
      if (optional) {
        onChange(null);
        setText(fallback === undefined ? "" : String(fallback));
      } else {
        setText(shownNumber(value, offset, fallback));
      }
      return;
    }
    const high = Math.max(min, max);
    const display = Math.min(high, Math.max(min, Math.round(parsed)));
    onChange(display - offset);
    setText(String(display));
  }

  return (
    <input
      id={id}
      data-field={field}
      className={className}
      type="number"
      min={min}
      max={max}
      disabled={disabled}
      placeholder={placeholder}
      value={text}
      aria-label={ariaLabel}
      aria-describedby={describedBy}
      aria-invalid={invalid || undefined}
      onFocus={() => {
        focused.current = true;
      }}
      onBlur={blur}
      onChange={(event) => {
        setText(event.target.value);
        commit(event.target.value);
      }}
    />
  );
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

/** A queue cap must stay under the tracks the queue can offer. */
function queueTracksFailure(draft: EventDraft, tracks: number | null): string | null {
  if (draft.mode !== "Queue" || tracks === null || tracks <= 0) {
    return null;
  }
  const cap = draft.queueClaimsPerParticipant;
  if (cap === null || cap === undefined || cap < tracks) {
    return null;
  }
  return `The queue has ${countOf(tracks, "track")}, so choose ${Math.max(1, tracks - 1)} or less.`;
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
  // A classic offer is claimed inside its round, so the claim window does
  // not raise this bound in either mode.
  const min = 1;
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
  bot,
  onAction,
  problem,
  onCreate,
  onSave,
}: {
  data: SetupData;
  timezone?: string;
  readiness: SetupReadiness | null;
  /** The shell's one bot state, so readiness does not say Connected when offline. */
  bot?: BotState;
  onAction: (label: string) => void;
  /** A refusal or a failure from the last save (MSW-202). */
  problem?: string | null;
  onCreate: (draft: EventDraft) => void | Promise<unknown>;
  onSave: (draft: EventDraft) => void;
}) {
  const editing = data.event !== null;
  const locked = editing && data.locked;
  const [step, setStep] = useState(() => {
    // D-122: create and edit share two steps: the settings, then the review.
    // A locked event has one page and no review.
    if (locked) {
      return 0;
    }
    const initial = new URLSearchParams(window.location.search).get("step");
    return initial === "review" || initial === "1" ? 1 : 0;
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
    // A step is a new page position. Move the heading into view first, then
    // give it focus without a second scroll, so the focused control is on
    // screen (UI review, step-change focus).
    titleRef.current?.scrollIntoView?.({ block: "start" });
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
  // D-033/D-126: both queue windows stay editable until the queue starts.
  const queueStarted =
    draft.mode === "Queue" &&
    (data.event?.stage === "Active" ||
      (data.event?.stage === "Paused" && data.event.seedRoundOpen !== true));

  // A queue draft that starts with no reminder already means "No reminder".
  // The 6-hour default only applies when a classic draft first enters Queue.
  const reminderTouched = useRef(draft.mode === "Queue");
  const [creating, setCreating] = useState(false);
  const creatingRef = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    if (!data.locked) {
      window.sessionStorage.setItem(draftKey, JSON.stringify(draft));
    }
  }, [draft, draftKey, data.locked]);

  async function createEvent() {
    if (creatingRef.current) {
      return;
    }
    // The draft stays until the create succeeds. A failure keeps the form and
    // the values, so the host can change one field and send it again.
    creatingRef.current = true;
    setCreating(true);
    try {
      await onCreate(draft);
      window.setTimeout(() => {
        if (!mounted.current) {
          window.sessionStorage.removeItem(draftKey);
        }
      }, 0);
    } catch {
      // The parent shows the error. Keep the form and the draft.
    } finally {
      creatingRef.current = false;
      if (mounted.current) {
        setCreating(false);
      }
    }
  }

  function changeMode(mode: EventDraft["mode"]) {
    update("mode", mode);
    if (mode === "Queue" && draft.claimReminderHours === null && !reminderTouched.current) {
      update("claimReminderHours", 6);
    }
  }

  function changeReminder(value: number | null) {
    reminderTouched.current = true;
    update("claimReminderHours", value);
  }

  useEffect(() => {
    const focus = new URLSearchParams(window.location.search).get("focus");
    if (focus === "queue-settings") {
      document.getElementById("queue-settings")?.scrollIntoView?.({ block: "start" });
    }
    if (focus === "visibility") {
      document.getElementById("visibility")?.scrollIntoView?.({ block: "center" });
    }
  }, [draft.mode]);
  const steps = createSteps(editing);

  function update<K extends keyof EventDraft>(key: K, value: EventDraft[K]) {
    setDraft((current) => ({ ...current, [key]: value }));
    // A refused value lives in Advanced. Open the disclosure that holds it in
    // the same event, so the host sees the field and the sentence together.
    if (!locked && shapeFailureOf({ ...draft, [key]: value }) !== null) {
      setAdvancedOpen(true);
    }
  }

  // The app derives the editing rounds from the seeded tracks: one round per
  // other track. A stored cap wins, and the field stays editable.
  const derivedRounds = data.event && data.event.tracks > 1 ? data.event.tracks - 1 : null;
  // One test for every field that Advanced holds, used both to open the
  // disclosure and to describe the shape line.
  function shapeFailureOf(next: EventDraft): string | null {
    if (locked) {
      return null;
    }
    return (
      roundsFailure(next, data.minExchangeRounds, derivedRounds) ??
      claimCapFailure(next) ??
      groupsFailure(next) ??
      timingFailure(next) ??
      claimReminderFailure(next) ??
      (releaseTimeInvalid(next) ? RELEASE_FAILURE : null)
    );
  }
  const reminderFailure = claimReminderFailure(draft);
  const releaseInvalid = releaseTimeInvalid(draft);
  const roundsErrorMessage = roundsFailure(draft, data.minExchangeRounds, derivedRounds);
  // Every impossible number is refused where the host typed it (MSW-276).
  // A locked field cannot change, so only the editable ones can fail.
  const draftFailure = locked
    ? null
    : (roundsErrorMessage ??
      claimCapFailure(draft) ??
      groupsFailure(draft) ??
      timingFailure(draft));
  const shapeFailure = shapeFailureOf(draft);
  const [advancedOpen, setAdvancedOpen] = useState(
    () =>
      locked ||
      shapeFailure !== null ||
      queueTracksFailure(draft, data.event?.tracks ?? null) !== null ||
      new URLSearchParams(window.location.search).get("advanced") === "1",
  );
  const nameMissing = draft.name.trim().length === 0;
  const isLast = locked || step === steps.length - 1;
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
  // D-033: the queue claim window stays editable in the schedule review, so
  // its range is refused at the field and at the save button.
  const claimFailure =
    locked && editable.has("claim_window")
      ? (claimWindowFailure(draft) ?? claimReminderFailure(draft))
      : null;
  const lock: SetupLock | undefined = locked ? { data, editable, lengthFailure } : undefined;
  const readinessBlock = readinessFailure(readiness);
  // A disabled Review or Create says why, next to the button. Each failure
  // has one sentence, and the field and the button repeat that same sentence.
  // Readiness gates the event that does not exist yet; editing an existing
  // event saves its settings without asking for the bot again.
  const blocker = locked
    ? (lengthFailure ?? claimFailure)
    : nameMissing
      ? NAME_FAILURE
      : (queueTracksFailure(draft, data.event?.tracks ?? null) ??
        draftFailure ??
        reminderFailure ??
        (releaseInvalid ? RELEASE_FAILURE : isLast && !editing ? readinessBlock : null));
  const saveDisabled = locked
    ? Boolean(lengthFailure || claimFailure)
    : nameMissing ||
      Boolean(draftFailure) ||
      Boolean(reminderFailure) ||
      queueTracksFailure(draft, data.event?.tracks ?? null) !== null ||
      releaseInvalid ||
      (!editing && Boolean(readinessBlock));
  const closeStep = closeVerb({ mode: draft.mode });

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
              ? `Set the shape before anyone sends a first track (seed). These choices lock when you ${closeStep}.`
              : `Set the shape for a new event. These choices lock when you ${closeStep}.`
            : locked && editable.size === 0
              ? "The event is revealed."
              : locked
                ? draft.mode === "Queue" && queueStarted
                  ? "The queue is running, so the claim and edit windows are read-only. You can still change the extension rule and auto-skip."
                  : `You closed ${draft.mode === "Queue" ? "joining" : "Round 1"}, so most settings are locked. You can still change the ${draft.mode === "Queue" ? "claim and edit windows" : "round lengths"}, the extension rule, and auto-skip.${draft.mode === "Queue" ? " Both windows lock when you start the queue." : ""}`
                : `Change the settings of ${data.event?.name}. These choices lock when you ${closeStep}.`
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

      <section className="card wizard-card" aria-labelledby="wizard-title">
        <div className="card__header">
          <div>
            <h2 id="wizard-title" ref={titleRef} tabIndex={-1}>
              {steps[step]?.label}
            </h2>
            <p className="card__subtitle">
              {locked ? (
                // The banner above states when the settings locked.
                <>
                  <Icon name="lock" size={14} />{" "}
                  {editable.size > 0
                    ? "Fields you can still change are open; the rest are read-only."
                    : "Every field is read-only."}
                </>
              ) : step === 0 ? (
                editing ? (
                  "Change the name and the mode here. Open Advanced to change the rounds, the groups, the timing, and the file formats."
                ) : (
                  "Give the event a name. The defaults work for most groups. Open Advanced to change the shape."
                )
              ) : editing ? (
                "Check what will happen, then save your changes."
              ) : (
                "Check what will happen, then create the event."
              )}
            </p>
          </div>
        </div>

        {step === 0 ? (
          <CreateStartStep
            draft={draft}
            update={update}
            onModeChange={changeMode}
            onReminderChange={changeReminder}
            timezone={timezone}
            minExchangeRounds={data.minExchangeRounds}
            derivedRounds={derivedRounds}
            roundsProblem={roundsProblem}
            people={data.event?.participants ?? null}
            tracks={data.event?.tracks ?? null}
            maxMib={data.maxFileMib}
            formats={data.formats}
            eventTracks={data.event?.tracks ?? 0}
            lock={lock}
            advancedOpen={advancedOpen}
            onAdvancedToggle={setAdvancedOpen}
          />
        ) : (
          <CreateReviewStep
            data={data}
            draft={draft}
            readiness={readiness}
            bot={bot}
            queueStarted={queueStarted}
            onEdit={setStep}
            onAction={onAction}
            onStatusPost={(statusPost) => update("statusPost", statusPost)}
          />
        )}
        {locked ? <AnnouncementSection locked draft={draft} onStatusPost={() => {}} /> : null}

        {locked && editable.size === 0 ? null : (
          <div className="wizard-actions" ref={footerRef}>
            {step === 0 ? (
              <span />
            ) : (
              <Button variant="secondary" onClick={() => setStep(0)}>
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
                  {isLast &&
                  !editing &&
                  readiness?.botConfigured &&
                  (!readiness.server ||
                    !readiness.announcementChannel ||
                    !readiness.revealChannel) ? (
                    <Button
                      variant="secondary"
                      onClick={() => onAction("Choose the server and channels")}
                    >
                      Choose the server and channels
                    </Button>
                  ) : null}
                </div>
              ) : null}
              {isLast ? (
                <Button
                  variant="primary"
                  actionId={editing ? "save-event-settings" : "create-event"}
                  icon="check"
                  onClick={() => (editing ? onSave(draft) : void createEvent())}
                  disabled={saveDisabled || creating}
                  describedBy={blocker ? "wizard-blocker" : undefined}
                >
                  {creating ? "Creating…" : editing ? "Save changes" : "Create event"}
                </Button>
              ) : (
                <Button
                  variant="primary"
                  actionId="continue-setup"
                  icon="arrow-right"
                  onClick={() => setStep(1)}
                  disabled={Boolean(blocker) || creating}
                  describedBy={blocker ? "wizard-blocker" : undefined}
                >
                  Review settings
                </Button>
              )}
            </div>
          </div>
        )}
      </section>
    </div>
  );
}

/**
 * The round window on a locked event: the bound the phase chain allows, the
 * reason for the change, and the round it applies from. It says why it is
 * read-only when no round can change (MSW-114, MSW-202).
 */
function LockedRoundWindow({
  draft,
  update,
  lock,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  lock: SetupLock;
}) {
  const { data, editable, lengthFailure } = lock;
  const lengthEditable = editable.has("round_length");
  const minHours = data.roundLengthMinHours;
  const maxHours = data.roundLengthMaxHours;
  const fromRound = data.roundLengthFromRound;
  const lengthHelp = lengthEditable
    ? draft.mode === "Queue"
      ? `Hours to edit and submit after a claim. The shortest is ${countOf(minHours, "hour")}. A claim that is open keeps its deadline.`
      : `New rounds use this length. The shortest is ${countOf(minHours, "hour")}. A round that is open keeps its deadline.`
    : (data.roundLengthLockedReason ??
      (draft.mode === "Queue" ? "The edit window is locked." : "The round length is locked."));
  return (
    <>
      <Field
        label={draft.mode === "Queue" ? "Edit window" : "Round window"}
        htmlFor="locked-round-window"
        helpId="locked-round-help"
        help={lengthHelp}
      >
        <div className="number-control">
          <NumberInput
            id="locked-round-window"
            field="locked-round-window"
            value={draft.roundWindowHours}
            min={minHours}
            max={maxHours}
            disabled={!lengthEditable}
            describedBy={
              lengthFailure ? "locked-round-help locked-round-window-error" : "locked-round-help"
            }
            invalid={Boolean(lengthFailure)}
            onChange={(next) => update("roundWindowHours", next ?? minHours)}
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
            value={draft.roundLengthReason}
            onChange={(event) =>
              update("roundLengthReason", event.target.value as EventDraft["roundLengthReason"])
            }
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
          {draft.mode === "Queue"
            ? "This length applies to new claims."
            : `This length applies from Round ${fromRound} onward.`}
        </p>
      ) : null}
    </>
  );
}

/** The status post switch, or its locked value. */
function AnnouncementSection({
  locked,
  draft,
  onStatusPost,
}: {
  locked: boolean;
  draft: EventDraft;
  onStatusPost: (statusPost: boolean) => void;
}) {
  return (
    <section className="review-section" aria-label="Announcement">
      <div className="review-section__head">
        <h3>Announcement</h3>
      </div>
      {locked ? (
        <dl className="review-grid">
          <ReviewRow
            label="Status post"
            value={draft.statusPost ? "On. The setting is locked." : "Off. The setting is locked."}
          />
        </dl>
      ) : (
        <StatusPostToggle checked={draft.statusPost} onChange={onStatusPost} />
      )}
    </section>
  );
}

function NameField({
  draft,
  update,
  disabled = false,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  disabled?: boolean;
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
        disabled={disabled}
        placeholder="For example, Spring Swap 2027"
        onChange={(event) => update("name", event.target.value)}
      />
    </Field>
  );
}

/**
 * R1 #4: the main choice of the event. The create path shows it second, right
 * after the name, never under Advanced.
 */
function ModeField({
  draft,
  update,
  onModeChange,
  disabled = false,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  onModeChange?: (mode: EventDraft["mode"]) => void;
  disabled?: boolean;
}) {
  return (
    <fieldset className="choice-field" disabled={disabled}>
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
                if (onModeChange) {
                  onModeChange(mode);
                } else {
                  update("mode", mode);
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
  disabled = false,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  disabled?: boolean;
}) {
  const grace = draft.autoSkipGraceHours ?? null;
  return (
    <fieldset className="form-grid" id="turn-rules" disabled={disabled}>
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
              <NumberInput
                id="auto-skip-hours"
                field="auto-skip-hours"
                value={grace}
                min={1}
                max={336}
                describedBy="auto-skip-help"
                onChange={(next) => update("autoSkipGraceHours", next ?? 1)}
              />
              <span>hours</span>
            </div>
          </Field>
        ) : null}
      </div>
    </fieldset>
  );
}

/** Every setting except the name. The one-step create path puts it in Advanced. */
function BasicsFields({
  draft,
  update,
  onModeChange,
  onReminderChange,
  timezone,
  minExchangeRounds,
  derivedRounds,
  roundsProblem,
  people,
  tracks,
  showMode = true,
  lock,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  onModeChange: (mode: EventDraft["mode"]) => void;
  onReminderChange: (value: number | null) => void;
  /** False where the page already shows the mode choice above. */
  showMode?: boolean;
  /** D-122: a locked event shows the same fields; only the open ones change. */
  lock?: SetupLock;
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
  const locked = lock !== undefined;
  const reminderFailure = claimReminderFailure(draft);
  const releaseInvalid = releaseTimeInvalid(draft);
  const roundsErrorMessage = roundsFailure(draft, minExchangeRounds, derivedRounds);
  const claimCapError = claimCapFailure(draft) ?? queueTracksFailure(draft, tracks);
  const claimWindowError = claimWindowFailure(draft);
  const roundWindowError = roundWindowFailure(draft);
  // The same bound in the message and the field.
  const roundWindowMin = 1;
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
      {showMode ? (
        <ModeField draft={draft} update={update} onModeChange={onModeChange} disabled={locked} />
      ) : null}

      <fieldset className="form-grid form-grid--pairs" disabled={locked}>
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
            <NumberInput
              id="rounds"
              field="rounds"
              value={draft.rounds}
              offset={1}
              optional
              min={2}
              max={roundsLimit(draft, derivedRounds) + 1}
              placeholder={
                derivedRounds === null ? "Follows the participants" : String(derivedRounds + 1)
              }
              describedBy={roundsMessage ? "rounds-help rounds-error" : "rounds-help"}
              invalid={Boolean(roundsMessage)}
              onChange={(next) => update("rounds", next)}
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
                ? "Everyone must edit in every round. If someone picks fewer tracks than there are rounds, the schedule cannot be built. Choose “Gaps allowed” to allow it."
                : "Each person picks how many tracks to edit. A round where someone does not edit gets a gap in the schedule."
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
              ? draft.mode === "Queue"
                ? "Participants see only the tracks they edit. Who seeded a track stays hidden."
                : "Participants see only their own assignments. Group names and which group seeded a track stay hidden."
              : // D-114: the one setting without participant anonymity.
                `This turns off anonymity between participants: people can work out who made what.${
                  draft.mode === "Queue"
                    ? " In queue mode, people see a live list of who edited what so far."
                    : ""
                }`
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
      </fieldset>
      {draft.mode !== "Queue" ? (
        <fieldset className="choice-field" disabled={locked}>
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
                    ? "The bot offers the track to one person at a time, for up to 3 offers. People who joined to fill in come before participants who take an extra turn."
                    : "You order a list. The bot offers the track down the list, one person at a time. People who joined to fill in still come first; your order applies inside each part."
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
                  <NumberInput
                    id="fill-in-claim-window"
                    field="fill-in-claim-window"
                    value={draft.fillInClaimWindowHours}
                    min={1}
                    max={48}
                    describedBy={
                      fillInClaimWindowError
                        ? "fill-in-claim-window-help fill-in-claim-window-error"
                        : "fill-in-claim-window-help"
                    }
                    invalid={Boolean(fillInClaimWindowError)}
                    onChange={(next) => update("fillInClaimWindowHours", next ?? 6)}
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
                  <NumberInput
                    id="fill-in-window"
                    field="fill-in-window"
                    value={draft.fillInWindowHours}
                    min={1}
                    max={336}
                    describedBy={
                      fillInWindowError
                        ? "fill-in-window-help fill-in-window-error"
                        : "fill-in-window-help"
                    }
                    invalid={Boolean(fillInWindowError)}
                    onChange={(next) => update("fillInWindowHours", next ?? 24)}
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
      <details className="advanced-settings" open={locked || undefined}>
        <summary>
          <Icon name="chevron-down" size={16} /> Advanced timing
        </summary>
        <div className="advanced-settings__body">
          {locked ? null : (
            <p className="field-help">Change these only when the group needs a different rhythm.</p>
          )}
          <div className="form-grid">
            {draft.mode === "Queue" ? (
              <Field
                label="Claim window"
                htmlFor="claim-window"
                helpId="claim-help"
                help="Time to accept an offer, in hours, before the track returns to the queue."
              >
                <div className="number-control">
                  <NumberInput
                    id="claim-window"
                    field="claim-window"
                    value={draft.claimWindowHours}
                    min={1}
                    max={48}
                    disabled={Boolean(lock) && !lock!.editable.has("claim_window")}
                    describedBy={claimWindowError ? "claim-help claim-window-error" : "claim-help"}
                    invalid={Boolean(claimWindowError)}
                    onChange={(next) => update("claimWindowHours", next ?? 1)}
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
            {lock ? (
              <LockedRoundWindow draft={draft} update={update} lock={lock} />
            ) : (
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
                  <NumberInput
                    id="round-window"
                    field="round-window"
                    value={draft.roundWindowHours}
                    min={roundWindowMin}
                    max={336}
                    describedBy={roundWindowError ? "round-help round-window-error" : "round-help"}
                    invalid={Boolean(roundWindowError)}
                    onChange={(next) => update("roundWindowHours", next ?? roundWindowMin)}
                  />
                  <span>hours</span>
                </div>
                {roundWindowError ? (
                  <div className="field-error" id="round-window-error" role="alert">
                    {roundWindowError}
                  </div>
                ) : null}
              </Field>
            )}
            {draft.mode !== "Queue" ? (
              // D-118: the last round can run longer, for the final mix.
              <Field
                label="Final round length"
                htmlFor="final-round-window"
                helpId="final-round-help"
                help={
                  lock
                    ? "Hours for the last round. Leave it empty to use the round window. Once the final round opens, its deadline stays."
                    : "Hours for the last round. Leave it empty to follow the round window."
                }
              >
                <div className="number-control">
                  {lock ? (
                    // Empty follows the round window. Once the final round
                    // opens, its deadline stays.
                    <NumberInput
                      id="final-round-window"
                      field="final-round-window"
                      value={draft.finalRoundWindowHours ?? null}
                      optional
                      min={1}
                      max={336}
                      disabled={!lock.editable.has("final_round_length")}
                      placeholder={String(draft.roundWindowHours)}
                      describedBy="final-round-help"
                      onChange={(next) => update("finalRoundWindowHours", next)}
                    />
                  ) : (
                    <NumberInput
                      id="final-round-window"
                      field="final-round-window"
                      value={draft.finalRoundWindowHours ?? null}
                      optional
                      min={1}
                      max={336}
                      fallback={draft.roundWindowHours}
                      describedBy="final-round-help"
                      onChange={(next) => update("finalRoundWindowHours", next)}
                    />
                  )}
                  <span>hours</span>
                </div>
              </Field>
            ) : null}
          </div>
          <TurnRulesFields
            draft={draft}
            update={update}
            disabled={
              locked && !(lock!.editable.has("extension_policy") || lock!.editable.has("auto_skip"))
            }
          />
        </div>
      </details>
      {draft.mode === "Queue" ? (
        <fieldset className="form-grid" id="queue-settings" disabled={locked}>
          {/* D-122: no expected-tracks number; the queue starts with the
              tracks that arrived. */}
          <p className="field-help" id="queue-tracks">
            {tracks === null
              ? "The queue starts with every first track that arrives before you close joining."
              : `The queue starts with every first track that arrives before you close joining: ${countOf(tracks, "track")} so far.`}
          </p>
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
                    tracks,
                  })
            } Enter 1 to 40.`}
          >
            <NumberInput
              id="queue-claims"
              field="queue-claims"
              value={draft.queueClaimsPerParticipant}
              optional
              min={1}
              max={tracks !== null && tracks > 1 ? tracks - 1 : 40}
              placeholder="From the tracks in the queue"
              describedBy={
                claimCapError ? "queue-claims-help queue-claims-error" : "queue-claims-help"
              }
              invalid={Boolean(claimCapError)}
              onChange={(next) => update("queueClaimsPerParticipant", next)}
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
            goes back to the queue, the bot tells you, and the same person gets it again only as a
            last resort.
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
                onReminderChange(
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
                <NumberInput
                  id="queue-claim-reminder-custom"
                  field="queue-claim-reminder-custom"
                  value={draft.claimReminderHours ?? 18}
                  min={1}
                  max={Math.max(1, draft.claimWindowHours - 1)}
                  ariaLabel="Custom claim reminder hours"
                  describedBy={reminderFailure ? "queue-claim-reminder-error" : undefined}
                  invalid={Boolean(reminderFailure)}
                  onChange={(next) => onReminderChange(next ?? 1)}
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
        </fieldset>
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
  onModeChange,
  onReminderChange,
  timezone,
  minExchangeRounds,
  derivedRounds,
  roundsProblem,
  people,
  tracks,
  maxMib,
  formats,
  lock,
  advancedOpen,
  onAdvancedToggle,
  eventTracks,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  onModeChange: (mode: EventDraft["mode"]) => void;
  onReminderChange: (value: number | null) => void;
  timezone?: string;
  minExchangeRounds: number;
  derivedRounds: number | null;
  roundsProblem: string | null;
  people: number | null;
  tracks: number | null;
  maxMib: number;
  formats: string[];
  /** Seeds already in the event. The mode is fixed after one. */
  eventTracks?: number;
  lock?: SetupLock;
  advancedOpen: boolean;
  onAdvancedToggle: (open: boolean) => void;
}) {
  const locked = lock !== undefined;
  const shapeFailure = locked
    ? null
    : (roundsProblem ??
      roundsFailure(draft, minExchangeRounds, derivedRounds) ??
      claimCapFailure(draft) ??
      queueTracksFailure(draft, tracks) ??
      groupsFailure(draft) ??
      timingFailure(draft) ??
      claimReminderFailure(draft) ??
      (releaseTimeInvalid(draft) ? RELEASE_FAILURE : null));

  return (
    <div className="wizard-grid">
      <NameField draft={draft} update={update} disabled={locked} />

      <ModeField
        draft={draft}
        update={update}
        onModeChange={onModeChange}
        disabled={locked || (eventTracks ?? 0) > 0}
      />
      {(eventTracks ?? 0) > 0 ? (
        <p className="field-help">
          The mode cannot change after a seed is in. The choice stays as it is.
        </p>
      ) : null}

      <p className="field-help" aria-live="polite" id="event-shape">
        {shapeFailure ? "Fix the field marked in Advanced." : shapeSummary(draft)}
      </p>

      <details
        className="advanced-settings"
        open={locked || advancedOpen}
        onToggle={(event) => {
          if (!locked) {
            onAdvancedToggle(event.currentTarget.open);
          }
        }}
      >
        <summary>
          <Icon name="chevron-down" size={16} /> Advanced
        </summary>
        <div className="advanced-settings__body">
          {locked ? null : (
            <p className="field-help">
              Keep the defaults for a normal event. Open this to change the rounds, the groups, the
              timing, and the file formats.
            </p>
          )}
          <BasicsFields
            draft={draft}
            update={update}
            onModeChange={onModeChange}
            showMode={false}
            timezone={timezone}
            minExchangeRounds={minExchangeRounds}
            derivedRounds={derivedRounds}
            roundsProblem={roundsProblem}
            people={people}
            tracks={tracks}
            lock={lock}
            onReminderChange={onReminderChange}
          />
          <FilesStep maxMib={maxMib} formats={formats} />
          <h3>Groups</h3>
          {draft.mode === "Queue" ? (
            <p className="field-help">
              The queue has no rounds and no groups. The claim window, edit window, claim cap, and
              release time are above.
            </p>
          ) : (
            <fieldset disabled={locked}>
              <GroupsStep draft={draft} update={update} />
            </fieldset>
          )}
        </div>
      </details>
    </div>
  );
}

function FilesStep({ maxMib, formats }: { maxMib: number; formats: string[] }) {
  const fromPack =
    formats.length !== DEFAULT_FORMATS.length ||
    formats.some((item) => !DEFAULT_FORMATS.includes(item));
  return (
    <div className="wizard-grid">
      <p className="field-help">
        {fromPack ? "The starter pack sets the formats" : "The app takes the default formats"}:{" "}
        {formats.map((item) => `.${item}`).join(", ")}.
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
        Groups decide who gets each track during a stretch of rounds. They limit how far a track
        travels only when you set a maximum round count.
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
          <NumberInput
            id="group-count"
            field="group-count"
            value={draft.groupMode === "Manual" ? draft.groupCount : null}
            min={1}
            max={4}
            disabled={draft.groupMode !== "Manual"}
            describedBy={
              groupCountError ? "group-count-help group-count-error" : "group-count-help"
            }
            invalid={Boolean(groupCountError)}
            placeholder={draft.groupMode === "Single group" ? "1" : "From the participants"}
            onChange={(next) => update("groupCount", next ?? 1)}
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
              ? "Between 2 and 20 people."
              : draft.groupMode === "Single group"
                ? "All people."
                : "Set from the participants."
          }
        >
          <NumberInput
            id="group-size"
            field="group-size"
            value={draft.groupMode === "Manual" ? draft.groupSize : null}
            min={2}
            max={20}
            disabled={draft.groupMode !== "Manual"}
            describedBy={groupSizeError ? "group-size-help group-size-error" : "group-size-help"}
            invalid={Boolean(groupSizeError)}
            placeholder={
              draft.groupMode === "Single group" ? "All people" : "From the participants"
            }
            onChange={(next) => update("groupSize", next ?? 2)}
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
  Flexible: "Gaps allowed",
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
  bot,
  onAction,
}: {
  readiness: SetupReadiness | null;
  draft: EventDraft;
  eventExists: boolean;
  /** The saved event, so a Draft can say that people can already join. */
  event?: EventSummary | null;
  bot?: BotState;
  onAction: (label: string) => void;
}) {
  // A test can render the step alone; the app always passes the live state.
  const botReady = bot ? bot.kind === "online" : readiness?.botConfigured === true;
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
          value={readiness?.botConfigured ? (bot?.chip ?? "Connected") : "No bot key"}
          action={
            botReady
              ? undefined
              : readiness?.botConfigured
                ? "Reconnect in Settings"
                : "Connect the bot"
          }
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
                ? event?.seedRoundOpen
                  ? "The pack can no longer change. People start from nothing."
                  : draft.mode === "Queue"
                    ? "Optional. Upload it before you open joining, or people start from nothing. The bot posts it in the announcement channel."
                    : "Optional. Upload it before you open Round 1, or people start from nothing. The bot posts it in the announcement channel."
                : "Optional. You can add it after you create the event."
          }
          // R1 #14: the link names the action and opens the upload itself.
          // Only a Draft accepts a pack: the engine refuses an upload in
          // every other stage, so the page does not offer one.
          action={!packReady && event?.stage === "Setup" ? "Upload the starter pack" : undefined}
          onAction={onAction}
        />
        {event?.stage === "Setup" ? (
          <ReadinessItem
            state="note"
            label="Joining"
            value={
              botReady && channelsReady
                ? earlySignupLine({ ...event, mode: draft.mode })
                : `${earlySignupLine({ ...event, mode: draft.mode })} Post the join message after the bot and channels are ready.`
            }
            // The Draft card on mission control owns the post action. It is
            // there only when the bot can post, so the link is too.
            action={botReady && channelsReady ? "Post the join message" : undefined}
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
  bot,
  queueStarted,
  onEdit,
  onAction,
  onStatusPost,
}: {
  data: SetupData;
  draft: EventDraft;
  readiness: SetupReadiness | null;
  bot?: BotState;
  queueStarted: boolean;
  onEdit: (step: number) => void;
  onAction: (label: string) => void;
  onStatusPost: (statusPost: boolean) => void;
}) {
  const editing = draft.rounds;
  const cap = draft.mode === "Queue" ? (draft.queueClaimsPerParticipant ?? null) : null;
  const derivedRounds = data.event && data.event.tracks > 1 ? data.event.tracks - 1 : null;
  const roundsErrorMessage = roundsFailure(draft, data.minExchangeRounds, derivedRounds);
  const claimCapError =
    claimCapFailure(draft) ?? queueTracksFailure(draft, data.event?.tracks ?? null);
  return (
    <div className="wizard-grid">
      {/* The name is the one value the host typed on the first step, so the
          review repeats it with one Edit back. */}
      <ReviewSection title="Event name" step={0} onEdit={onEdit}>
        <ReviewRow label="Name" value={draft.name.trim() || "No name yet"} />
      </ReviewSection>
      <ReviewSection title="What will happen" step={0}>
        <ReviewRow label="Event mode" value={draft.mode === "Queue" ? "Queue" : "Rounds"} />
        <ReviewRow
          label="Rounds"
          value={
            roundsErrorMessage
              ? roundsErrorMessage
              : draft.mode === "Queue"
                ? "No rounds. A shared queue."
                : editing === null
                  ? `One per track, set when you ${closeVerb(draft)}`
                  : `Up to ${countOf(editing + 1, "round")}`
          }
        />
        <ReviewRow
          label={draft.mode === "Queue" ? "Joining" : "Round 1"}
          value="Each person sends one first track. A late first track waits for you to accept it."
        />
        {/* R3 #11: a claim cap is a queue word. In rounds mode each person
            picks how many tracks to edit (D-117). */}
        {draft.mode === "Queue" ? (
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
                      tracks: data.event?.tracks ?? null,
                    })
            }
          />
        ) : (
          <ReviewRow
            label="Tracks per person"
            value="Each person picks how many tracks to edit when they join."
          />
        )}
        <ReviewRow
          label="Starter pack"
          value={
            readiness?.packUploaded
              ? "Uploaded. The bot posts it in the announcement channel."
              : "Optional. Add one on mission control. The bot posts it in the announcement channel."
          }
        />
        <ReviewRow label="Lock" value={lockSentence(draft.mode, queueStarted)} />
        <ReviewRow
          label={draft.mode === "Queue" ? "Edit window" : "Round window"}
          value={countOf(draft.roundWindowHours, "hour")}
        />
        {draft.mode === "Queue" ? null : (
          <ReviewRow
            label="Final round"
            value={countOf(draft.finalRoundWindowHours ?? draft.roundWindowHours, "hour")}
          />
        )}
      </ReviewSection>
      <AnnouncementSection locked={data.locked} draft={draft} onStatusPost={onStatusPost} />
      <ReadinessCheck
        readiness={readiness}
        draft={draft}
        eventExists={data.event !== null}
        event={data.event}
        bot={bot}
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
      {data.warnings.length > 0 ? (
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
      ) : null}

      <details className="advanced-settings review-preview">
        <summary>Preview the join message</summary>
        <div className="advanced-settings__body">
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
        </div>
      </details>

      {packPreview ? (
        <details className="advanced-settings review-preview">
          <summary>{messages.pack.preview}</summary>
          <div className="advanced-settings__body">
            <p className="field-help">{messages.pack.previewDetail}</p>
            <pre className="preview-text" tabIndex={0}>
              {packPreview}
            </pre>
          </div>
        </details>
      ) : null}
    </>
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
