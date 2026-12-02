import { useEffect, useRef, useState, type ReactNode } from "react";
import type { EventDraft, SetupData, SetupReadiness } from "../types";
import { Button, Dialog, Field, PageHeader, Skeleton, Toggle } from "../components";
import { Icon } from "../icons";
import { JoinInstructions } from "./JoinInstructions";
import { claimCapSentence } from "../components/claimCap";
import { StatusPostToggle } from "../StatusPostToggle";
import { countOf, format, messages } from "../i18n";

/** A clock hour, always in the 24-hour form that host copy uses. */
const hourOptions = Array.from({ length: 24 }, (_, hour) => ({
  value: hour,
  label: `${String(hour).padStart(2, "0")}:00`,
}));

function HourOfDayField({
  id,
  field,
  label,
  helpId,
  help,
  value,
  onChange,
}: {
  id: string;
  field: string;
  label: string;
  helpId: string;
  help: string;
  value: number;
  onChange: (hour: number) => void;
}) {
  return (
    <Field label={label} htmlFor={id} helpId={helpId} help={help}>
      <select
        id={id}
        data-field={field}
        className="input"
        aria-describedby={helpId}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      >
        {hourOptions.map((hour) => (
          <option value={hour.value} key={hour.value}>
            {hour.label}
          </option>
        ))}
      </select>
    </Field>
  );
}

function stepEntries(editing: boolean) {
  return [
    { id: "basics", label: "Basics", detail: "Name, mode, windows" },
    {
      id: "files",
      label: "Starter pack",
      detail: "Type and review",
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
const RELEASE_FAILURE = "Use a 24-hour time, for example 18:00.";

/**
 * A size preset. It writes two existing fields; the total rounds are the
 * editing rounds plus the seed round (MSW-163).
 */
const setupPresets = [
  { id: "small", label: "Small (4–6 people)", rounds: 3, claimCap: 3 },
  { id: "medium", label: "Medium (8–12 people)", rounds: 7, claimCap: 7 },
  { id: "large", label: "Large (16–24 people)", rounds: 15, claimCap: 15 },
] as const;

type SetupPreset = (typeof setupPresets)[number];

/** The shape fields that the override label can name. Name and zone stay out. */
const shapeLabels: Partial<Record<keyof EventDraft, string>> = {
  mode: "mode",
  rounds: "editing rounds",
  claimWindowHours: "claim window",
  roundWindowHours: "round window",
  quietHoursStart: "quiet hours start",
  quietHoursEnd: "quiet hours end",
  packType: "starter pack type",
  packRequired: "starter pack requirement",
  groupMode: "group suggestion",
  groupCount: "groups",
  groupSize: "people per group",
  rotation: "rotation",
  swapCadence: "swap cadence",
  scheduleVisibility: "schedule visibility",
  handoffPolicy: "participation",
  asyncExpectedSongs: "expected tracks",
  asyncClaimsPerParticipant: "claim cap",
  asyncReleaseTime: "release time",
  asyncLateSeeds: "late seeds",
  claimReminderHours: "claim reminder",
  expiryProtection: "expiry protection",
  reofferAfterExpiry: "re-offer after expiry",
  fillInWindowHours: "fill-in edit window",
  fillInClaimWindowHours: "fill-in claim window",
  fillInFlow: "fill-in flow",
};

/** The shape fields that differ from the draft at the last preset click. */
function changedShape(before: EventDraft, draft: EventDraft): string[] {
  return (Object.keys(shapeLabels) as Array<keyof EventDraft>).flatMap((key) => {
    const a = before[key];
    const b = draft[key];
    const differs =
      Array.isArray(a) || Array.isArray(b) ? JSON.stringify(a) !== JSON.stringify(b) : a !== b;
    return differs ? [shapeLabels[key]!] : [];
  });
}

/** The preset that the draft still matches, if any. No preset id is stored. */
function matchingPreset(draft: EventDraft): SetupPreset | null {
  return (
    setupPresets.find(
      (preset) =>
        draft.rounds === preset.rounds && draft.asyncClaimsPerParticipant === preset.claimCap,
    ) ?? null
  );
}

/** Total rounds, editing rounds, and the claim cap in one derived line. */
function shapeSummary(draft: EventDraft): string {
  const editing = draft.rounds;
  const cap = draft.asyncClaimsPerParticipant ?? editing;
  // The per-person limit in plain words; "cap 3" is jargon (MSW-206).
  const limit = cap !== null ? `each person edits at most ${countOf(cap, "track")}` : null;
  if (draft.mode === "Async") {
    return limit ? `Queue · ${limit}` : "Queue · edits per person from the seeded tracks";
  }
  if (editing === null) {
    return limit
      ? `Rounds follow the seeded track count · ${limit}`
      : "Rounds follow the seeded track count · edits per person from the participants";
  }
  return `${countOf(editing + 1, "round")} · ${countOf(editing, "editing round")}${
    limit ? ` · ${limit}` : ""
  }`;
}

function claimReminderInvalid(draft: EventDraft): boolean {
  return (
    draft.mode === "Async" &&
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
  return draft.mode === "Async" && !/^([01]\d|2[0-3]):[0-5]\d$/.test(draft.asyncReleaseTime);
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

/** The refusal at the rounds field. It names the range that the field allows. */
function roundsRangeFailure(draft: EventDraft, derivedRounds: number | null): string | null {
  const limit = roundsLimit(draft, derivedRounds);
  if (!outOfRange(draft.rounds, 1, limit)) {
    return null;
  }
  return limit === 1
    ? `Enter ${countOf(1, "editing round")}.`
    : `Enter 1 to ${countOf(limit, "editing round")}.`;
}

/** The claim cap is the per-person limit. Enter 1 to 40. */
function claimCapFailure(draft: EventDraft): string | null {
  return outOfRange(draft.asyncClaimsPerParticipant, 1, 40)
    ? "Enter a claim cap from 1 to 40."
    : null;
}

function expectedTracksFailure(draft: EventDraft): string | null {
  return outOfRange(draft.asyncExpectedSongs, 1, 1000) ? "Enter 1 to 1000 expected tracks." : null;
}

/** Manual groups: 1 to 4 groups, 2 to 20 people in each group. */
function groupCountFailure(draft: EventDraft): string | null {
  return draft.mode !== "Async" &&
    draft.groupMode === "Manual" &&
    outOfRange(draft.groupCount, 1, 4)
    ? "Enter 1 to 4 groups."
    : null;
}

function groupSizeFailure(draft: EventDraft): string | null {
  return draft.mode !== "Async" &&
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
  return draft.mode === "Async" && outOfRange(draft.claimWindowHours, 1, 48)
    ? "Enter a claim window from 1 to 48 hours."
    : null;
}

function roundWindowFailure(draft: EventDraft): string | null {
  return outOfRange(draft.roundWindowHours, 12, 336)
    ? `Enter ${draft.mode === "Async" ? "an edit window" : "a round window"} from 12 to 336 hours.`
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
  return draft.mode !== "Async" && minimum > 0 && draft.rounds !== null && draft.rounds < minimum;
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
    ? `The event already has ${minimum} editing rounds. A shorter length would drop a planned round.`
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

  const [startAnotherOpen, setStartAnotherOpen] = useState(false);

  function startAnotherEvent() {
    window.sessionStorage.removeItem(draftKey);
    onCreate(draft);
  }

  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("focus") === "async-settings") {
      document.getElementById("async-settings")?.scrollIntoView?.({ block: "start" });
    }
  }, [draft.mode]);
  const activeSteps =
    draft.mode === "Async"
      ? stepEntries(editing).map((entry) =>
          entry.id === "groups"
            ? { ...entry, label: "Queue", detail: "Claims, batches, late seeds" }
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
      ? `Enter ${draft.mode === "Async" ? "an edit window" : "a round window"} from ${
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
    draft.mode === "Async" ||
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
              ? "Set the shape before anyone seeds a track. These choices lock when you start the event."
              : "Set the shape for a new event. The current event is unchanged. These choices lock when you start the event."
            : locked && editable.size === 0
              ? "The event is revealed."
              : locked
                ? "The plan is set, so most settings are locked. You can change the round length and the quiet hours."
                : `Change the settings of ${data.event?.name}. These choices lock when you start the event.`
        }
        actions={
          editing ? (
            <Button variant="secondary" icon="plus" onClick={() => setStartAnotherOpen(true)}>
              Start another event
            </Button>
          ) : (
            <span className="page-header__note">New event draft</span>
          )
        }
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
                    : step === 2 && draft.mode === "Async"
                      ? "The queue has one list for everyone. Claims, release batches, and late seeds are set in Basics. There are no groups."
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
                />
              ) : (
                <CreateReviewStep
                  data={data}
                  draft={draft}
                  timezone={timezone}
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
            {editing && step === 1 ? <FilesStep draft={draft} update={update} /> : null}
            {editing && step === 2 ? (
              draft.mode === "Async" ? (
                <div className="wizard-grid">
                  <p className="field-help">
                    The queue has no rounds and no groups. The claim window, edit window, expected
                    tracks, claim cap, release time, and late-seed policy are in Basics.
                  </p>
                  <p className="field-help">
                    Claim reminder:{" "}
                    {draft.claimReminderHours === null
                      ? "none"
                      : `${draft.claimReminderHours} hours after the offer`}
                    . Release time: {draft.asyncReleaseTime}. Expiry:{" "}
                    {draft.expiryProtection === "host_review"
                      ? "host review"
                      : "strike and cooldown"}
                    .
                  </p>
                  <Button variant="secondary" onClick={() => setStep(0)}>
                    Edit async settings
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
                      <Button
                        variant="secondary"
                        onClick={() => onAction("Connect the bot")}
                      >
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

      {startAnotherOpen ? (
        <Dialog
          title="Start another event?"
          labelledBy="start-another-title"
          onClose={() => setStartAnotherOpen(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setStartAnotherOpen(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                actionId="start-another-event"
                onClick={() => {
                  setStartAnotherOpen(false);
                  startAnotherEvent();
                }}
              >
                Start another event
              </Button>
            </>
          }
        >
          <p>
            {data.event?.name} keeps its own settings and stays the current event until the new
            event is ready. A new event starts with the values on this page. You can change them
            before you save it.
          </p>
        </Dialog>
      ) : null}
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
  // The reason belongs to the next length change, so the select starts empty.
  const [reasonPicked, setReasonPicked] = useState(false);
  const lengthReason = data.roundLengthLockedReason;
  const showLength = lengthEditable || lengthReason !== null;
  const minHours = data.roundLengthMinHours;
  const maxHours = data.roundLengthMaxHours;
  const fromRound = data.roundLengthFromRound;
  const lengthHelp = lengthEditable
    ? draft.mode === "Async"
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
                label={draft.mode === "Async" ? "Edit window" : "Round window"}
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
              {editable.has("quiet_hours") ? (
                <>
                  <HourOfDayField
                    id="locked-quiet-start"
                    field="locked-quiet-start"
                    label="Quiet hours start"
                    helpId="locked-quiet-start-help"
                    help="Reminders wait during these local hours. Use the same start and end hour to turn quiet hours off."
                    value={draft.quietHoursStart}
                    onChange={(hour) => update("quietHoursStart", hour)}
                  />
                  <HourOfDayField
                    id="locked-quiet-end"
                    field="locked-quiet-end"
                    label="Quiet hours end"
                    helpId="locked-quiet-end-help"
                    help="The first local hour when a reminder can arrive."
                    value={draft.quietHoursEnd}
                    onChange={(hour) => update("quietHoursEnd", hour)}
                  />
                </>
              ) : null}
            </div>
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
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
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
      <fieldset className="choice-field">
        <legend className="field-label">Mode</legend>
        <div className="choice-row" role="radiogroup" aria-label="Event mode">
          {(["Classic", "Async"] as const).map((mode) => (
            <button
              key={mode}
              type="button"
              role="radio"
              aria-checked={draft.mode === mode}
              className={`choice-card ${draft.mode === mode ? "choice-card--active" : ""}`}
              onClick={() => {
                update("mode", mode);
                if (mode === "Async" && draft.claimReminderHours === null) {
                  update("claimReminderHours", 6);
                }
              }}
            >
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
            </button>
          ))}
        </div>
      </fieldset>

      <div className="form-grid form-grid--pairs">
        {draft.mode !== "Async" ? (
          <Field
            label={
              derivedRounds === null
                ? "Editing rounds"
                : `Editing rounds · from ${derivedRounds + 1} tracks`
            }
            htmlFor="rounds"
            helpId="rounds-help"
            help={
              derivedRounds === null
                ? draft.handoffPolicy === "Strict"
                  ? "One seed round plus one editing round for each other track. Leave empty to use the seeded track count. When everyone edits every round, the limit is 20."
                  : "One seed round plus one editing round for each other track. Leave empty to use the seeded track count. Enter 1 to 40."
                : `One round per other track. Enter 1 to ${roundsLimit(draft, derivedRounds)}.`
            }
          >
            <input
              id="rounds"
              data-field="rounds"
              aria-describedby={roundsMessage ? "rounds-help rounds-error" : "rounds-help"}
              aria-invalid={roundsMessage ? true : undefined}
              className="input"
              type="number"
              min={1}
              max={roundsLimit(draft, derivedRounds)}
              value={draft.rounds ?? derivedRounds ?? ""}
              placeholder="Leave empty"
              onChange={(event) =>
                update("rounds", event.target.value ? Number(event.target.value) : null)
              }
            />
            {roundsMessage ? (
              <div className="field-error" id="rounds-error" role="alert">
                {roundsMessage}
              </div>
            ) : null}
          </Field>
        ) : null}
        {draft.mode !== "Async" ? (
          <Field
            label="Participation"
            htmlFor="handoff-policy"
            helpId="handoff-policy-help"
            help={
              draft.handoffPolicy === "Strict"
                ? "A claim cap below the round count blocks the schedule."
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
              : "Warning: the open schedule shows everyone who edits which track in each round. Seed owners, titles, and comments stay hidden until the reveal."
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
            <option value="Open">Open schedule (names visible)</option>
          </select>
        </Field>
      </div>
      {draft.mode !== "Async" ? (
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
          {draft.mode === "Async" ? (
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
            label={draft.mode === "Async" ? "Edit window" : "Round window"}
            htmlFor="round-window"
            helpId="round-help"
            help={
              draft.mode === "Async"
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
          <HourOfDayField
            id="quiet-start"
            field="quiet-start"
            label="Quiet hours start"
            helpId="quiet-start-help"
            help="Reminders wait during these local hours. Use the same start and end hour to turn quiet hours off."
            value={draft.quietHoursStart}
            onChange={(hour) => update("quietHoursStart", hour)}
          />
          <HourOfDayField
            id="quiet-end"
            field="quiet-end"
            label="Quiet hours end"
            helpId="quiet-end-help"
            help="The first local hour when a reminder can arrive."
            value={draft.quietHoursEnd}
            onChange={(hour) => update("quietHoursEnd", hour)}
          />
        </div>
      </details>
      {draft.mode === "Async" ? (
        <div className="form-grid" id="async-settings">
          <Field
            label="Expected tracks"
            htmlFor="async-songs"
            helpId="async-songs-help"
            help="The planned number of seeded tracks. One track per seeded participant. The queue starts only when this number is reached. Enter 1 to 1000."
          >
            <input
              id="async-songs"
              data-field="async-songs"
              className="input"
              type="number"
              min={1}
              max={1000}
              aria-describedby={
                expectedTracksError ? "async-songs-help async-songs-error" : "async-songs-help"
              }
              aria-invalid={expectedTracksError ? true : undefined}
              value={draft.asyncExpectedSongs ?? ""}
              placeholder="From the seeded tracks"
              onChange={(event) =>
                update("asyncExpectedSongs", event.target.value ? Number(event.target.value) : null)
              }
            />
            {expectedTracksError ? (
              <div className="field-error" id="async-songs-error" role="alert">
                {expectedTracksError}
              </div>
            ) : null}
          </Field>
          <Field
            label="Claim cap"
            htmlFor="async-claims"
            helpId="async-claims-help"
            help={`${
              claimCapError
                ? "The claim cap is the most tracks that one person edits."
                : claimCapSentence({
                    cap: draft.asyncClaimsPerParticipant,
                    people,
                    tracks: draft.asyncExpectedSongs ?? tracks,
                  })
            } Enter 1 to 40.`}
          >
            <input
              id="async-claims"
              data-field="async-claims"
              className="input"
              type="number"
              min={1}
              max={40}
              aria-describedby={
                claimCapError ? "async-claims-help async-claims-error" : "async-claims-help"
              }
              aria-invalid={claimCapError ? true : undefined}
              value={draft.asyncClaimsPerParticipant ?? ""}
              placeholder="From the participants"
              onChange={(event) =>
                update(
                  "asyncClaimsPerParticipant",
                  event.target.value ? Number(event.target.value) : null,
                )
              }
            />
            {claimCapError ? (
              <div className="field-error" id="async-claims-error" role="alert">
                {claimCapError}
              </div>
            ) : null}
          </Field>
          <Field
            label="Release time"
            htmlFor="async-release"
            helpId="async-release-help"
            help={`The first daily batch starts at this time in ${zone}. The second batch follows two hours later. The release keeps this wall-clock time across a daylight-saving change.`}
          >
            {/* A text field keeps the 24-hour form that every other host
                time uses; the browser time control shows AM/PM in some
                locales and then two formats sit on one screen. */}
            <input
              id="async-release"
              data-field="async-release"
              className="input"
              type="text"
              inputMode="numeric"
              pattern="[0-2][0-9]:[0-5][0-9]"
              maxLength={5}
              placeholder="18:00"
              aria-invalid={releaseInvalid ? true : undefined}
              aria-describedby={
                releaseInvalid ? "async-release-help async-release-error" : "async-release-help"
              }
              value={draft.asyncReleaseTime}
              onChange={(event) => update("asyncReleaseTime", event.target.value)}
            />
            {releaseInvalid ? (
              <div className="field-error" id="async-release-error" role="alert">
                {RELEASE_FAILURE}
              </div>
            ) : null}
          </Field>
          <div>
            <Toggle
              checked={draft.asyncLateSeeds}
              onChange={(checked) => update("asyncLateSeeds", checked)}
              label="Accept late seeds"
              description="Off by default. A late seed changes the track count and the target. The host must confirm it."
            />
          </div>
          <Field
            label="Expiry protection"
            htmlFor="async-expiry-protection"
            helpId="async-expiry-protection-help"
            help="An expired offer never counts as seen. Strike and cooldown starts a 24-hour cooldown at the first expiry and pauses the participant at the second expiry. Cooldown only never pauses. Host review opens a decision. None has no automatic effect."
          >
            <select
              id="async-expiry-protection"
              data-field="async-expiry-protection"
              className="input"
              aria-describedby="async-expiry-protection-help"
              value={draft.expiryProtection}
              onChange={(event) =>
                update("expiryProtection", event.target.value as EventDraft["expiryProtection"])
              }
            >
              <option value="strike_cooldown">Strike and cooldown</option>
              <option value="cooldown_only">Cooldown only</option>
              <option value="host_review">Host review</option>
              <option value="none">None</option>
            </select>
          </Field>
          <Field
            label="Re-offer after expiry"
            htmlFor="async-reoffer"
            helpId="async-reoffer-help"
            help={
              <>
                Never: the app never offers the same track to the same person again.
                <br />
                After cooldown: the app can offer it again after the 24-hour cooldown.
                <br />
                Last resort: only when no other person can take the track.
                <br />
                Host decides: the expiry opens a decision for you.
              </>
            }
          >
            <select
              id="async-reoffer"
              data-field="async-reoffer"
              className="input"
              aria-describedby="async-reoffer-help"
              value={draft.reofferAfterExpiry}
              onChange={(event) =>
                update("reofferAfterExpiry", event.target.value as EventDraft["reofferAfterExpiry"])
              }
            >
              <option value="never">Never</option>
              <option value="after_cooldown">After cooldown</option>
              <option value="last_resort">Last resort</option>
              <option value="host_decides">Host decides</option>
            </select>
          </Field>
          <Field
            label="Claim reminder"
            htmlFor="async-claim-reminder"
            helpId="async-claim-reminder-help"
            help={`The bot sends one reminder to the person editing before the claim window ends. Choose 6 or 12 hours after the offer, or enter a custom time.`}
          >
            <select
              id="async-claim-reminder"
              data-field="async-claim-reminder"
              className="input"
              aria-describedby={
                reminderFailure
                  ? "async-claim-reminder-help async-claim-reminder-error"
                  : "async-claim-reminder-help"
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
                  id="async-claim-reminder-custom"
                  data-field="async-claim-reminder-custom"
                  aria-label="Custom claim reminder hours"
                  aria-describedby={reminderFailure ? "async-claim-reminder-error" : undefined}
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
              <div className="field-error" id="async-claim-reminder-error" role="alert">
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
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
  timezone?: string;
  minExchangeRounds: number;
  derivedRounds: number | null;
  roundsProblem: string | null;
  people: number | null;
  tracks: number | null;
}) {
  const [applied, setApplied] = useState<EventDraft | null>(() =>
    matchingPreset(draft) ? { ...draft } : null,
  );
  const active = matchingPreset(draft);
  // The count is derived from the honoured draft fields; no preset id is
  // stored with the event.
  const changed = applied ? changedShape(applied, draft) : [];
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

  function applyPreset(preset: SetupPreset) {
    const next = {
      ...draft,
      rounds: preset.rounds,
      asyncClaimsPerParticipant: preset.claimCap,
    };
    update("rounds", preset.rounds);
    update("asyncClaimsPerParticipant", preset.claimCap);
    setApplied(next);
  }

  return (
    <div className="wizard-grid">
      <NameField draft={draft} update={update} />

      <fieldset className="choice-field">
        <legend className="field-label">Event size</legend>
        <p className="field-help" id="event-size-help">
          A preset sets the total rounds, the editing rounds, and the claim cap together.
        </p>
        <div className="chip-row" role="group" aria-label="Event size">
          {setupPresets.map((preset) => {
            const pressed = active?.id === preset.id;
            return (
              <button
                key={preset.id}
                type="button"
                className={`chip ${pressed ? "chip--active" : ""}`}
                aria-pressed={pressed}
                aria-describedby="event-size-help"
                onClick={() => applyPreset(preset)}
              >
                {preset.label}
              </button>
            );
          })}
        </div>
      </fieldset>

      <p className="field-help" aria-live="polite" id="event-shape">
        {shapeFailure ? "Fix the field marked in Advanced." : shapeSummary(draft)}
      </p>
      {changed.length > 0 && applied ? (
        <p className="field-help">
          Custom, {changed.length} changed · {changed.join(", ")}
        </p>
      ) : null}

      <details className="advanced-settings" open={shapeError || undefined}>
        <summary>
          <Icon name="chevron-down" size={16} /> Advanced
        </summary>
        <p className="field-help">
          Keep the defaults for a normal event. Open this to change the mode, the rounds, the pack,
          the groups, and the timing.
        </p>
        <BasicsFields
          draft={draft}
          update={update}
          timezone={timezone}
          minExchangeRounds={minExchangeRounds}
          derivedRounds={derivedRounds}
          roundsProblem={roundsProblem}
          people={people}
          tracks={tracks}
        />
        <h3>Starter pack and files</h3>
        <FilesStep draft={draft} update={update} />
        <h3>Groups</h3>
        {draft.mode === "Async" ? (
          <p className="field-help">
            The queue has no rounds and no groups. The claim window, edit window, expected tracks,
            claim cap, release time, and late-seed policy are above.
          </p>
        ) : (
          <GroupsStep draft={draft} update={update} />
        )}
      </details>
    </div>
  );
}

function FilesStep({
  draft,
  update,
}: {
  draft: EventDraft;
  update: <K extends keyof EventDraft>(key: K, value: EventDraft[K]) => void;
}) {
  return (
    <div className="wizard-grid">
      <div className="form-grid">
        <Field
          label="Starter pack type"
          htmlFor="pack-type"
          help={
            draft.packType === "None"
              ? "No starter pack. People make a seed from scratch, and Round 1 opens without an upload."
              : draft.packType === "Reference track"
                ? "One track that sets the style. People must not use its audio."
                : draft.packType === "Samples only"
                  ? "Samples only. People use their own module."
                  : "The module template and samples people start from."
          }
          helpId="pack-help"
        >
          <select
            id="pack-type"
            data-field="pack-type"
            aria-describedby="pack-help"
            className="input"
            value={draft.packType}
            onChange={(event) => update("packType", event.target.value as EventDraft["packType"])}
          >
            <option>Module template + samples</option>
            <option>Samples only</option>
            <option>Reference track</option>
            <option>None</option>
          </select>
        </Field>
        {draft.packType === "Module template + samples" || draft.packType === "Samples only" ? (
          <div className="field">
            <Toggle
              checked={draft.packRequired}
              onChange={(next) => update("packRequired", next)}
              label="A pack is required before Round 1 opens"
              description="On, the seed round waits for your pack upload. Off, it opens without the pack."
            />
          </div>
        ) : null}
      </div>

      <p className="field-help">
        {draft.packType === "Module template + samples"
          ? "Your starter file sets the track format for every seed and edit."
          : `The app takes the default formats: ${DEFAULT_FORMATS.map((item) => `.${item}`).join(", ")}.`}
      </p>

      <div className="fact-row">
        <span>
          <Icon name="shield" size={18} />
          Metadata scrub and A/B render
        </span>
        <span className="card__meta">20 MB cap</span>
      </div>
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
      <div className="form-grid">
        <Field
          label="Group suggestion"
          htmlFor="group-mode"
          helpId="group-mode-help"
          help={
            draft.groupMode === "Manual"
              ? "Set the group count and size yourself. Soft bounds are 5 to 12 people."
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
          help="What moves when a group phase ends."
        >
          <select
            id="rotation"
            data-field="rotation"
            aria-describedby="rotation-help"
            className="input"
            value={draft.rotation}
            onChange={(event) => update("rotation", event.target.value as EventDraft["rotation"])}
          >
            <option>Participants</option>
            <option>Track pools</option>
            <option>Merge/re-split</option>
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
              ? "Between 2 and 20 people. Soft bounds are 5 to 12."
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
        <Field
          label="Swap cadence"
          htmlFor="cadence"
          helpId="cadence-help"
          help={
            cadenceRounds === null
              ? "When groups rotate. The default rotates every few rounds; the round count sets how many."
              : `When groups rotate. The default rotates every ${countOf(cadenceRounds, "round")}, from ${countOf(draft.rounds ?? 0, "editing round")}.`
          }
        >
          <select
            id="cadence"
            data-field="cadence"
            aria-describedby="cadence-help"
            className="input"
            value={draft.swapCadence}
            onChange={(event) =>
              update("swapCadence", event.target.value as EventDraft["swapCadence"])
            }
          >
            <option value="K rounds">
              {cadenceRounds === null
                ? "Every few rounds, set when the participants are fixed"
                : `Every ${cadenceRounds === 1 ? "round" : `${cadenceRounds} rounds`}`}
            </option>
            <option value="Calendar">On a calendar date</option>
            <option value="Host-triggered">When the host triggers it</option>
            <option value="Exhausted">When a group exhausts</option>
          </select>
        </Field>
      </div>

      <div className="note-card">
        <span className="note-card__icon">
          <Icon name="users" size={20} />
        </span>
        <div>
          <h3>Groups are hidden from participants</h3>
          <p>
            Participants see their current assignment and their own season. They never see a group
            name, another group, or the fun score.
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
  onAction,
}: {
  readiness: SetupReadiness | null;
  draft: EventDraft;
  eventExists: boolean;
  onAction: (label: string) => void;
}) {
  const botReady = readiness?.botConfigured === true;
  const channelsReady =
    readiness !== null &&
    Boolean(readiness.server && readiness.announcementChannel && readiness.revealChannel);
  const packNeeded = draft.packType !== "None";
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
          state={!packNeeded || packReady ? "ready" : "note"}
          label="Starter pack"
          value={
            !packNeeded
              ? "Not needed. People make a seed from scratch."
              : packReady
                ? "Uploaded."
                : eventExists
                  ? draft.mode === "Async"
                    ? "Not uploaded. Upload it before you open seed intake."
                    : "Not uploaded. Upload it before you open Round 1."
                  : "Added after you create the event."
          }
          action={packNeeded && !packReady && eventExists ? "Open Mission control" : undefined}
          onAction={onAction}
        />
      </ul>
    </section>
  );
}

const packMessage: Record<EventDraft["packType"], string> = {
  "Module template + samples": "Module template and samples. People start from the template.",
  "Samples only": "Samples only. People bring their own module.",
  "Reference track": "One reference track. People match the style and do not use its audio.",
  None: "No starter pack. People make a seed from scratch.",
};

/**
 * The one consequence summary on the create path. It says what will happen;
 * the fields are one disclosure away (MSW-164).
 */
function CreateReviewStep({
  data,
  draft,
  timezone,
  readiness,
  onEdit,
  onAction,
  onStatusPost,
}: {
  data: SetupData;
  draft: EventDraft;
  timezone?: string;
  readiness: SetupReadiness | null;
  onEdit: (step: number) => void;
  onAction: (label: string) => void;
  onStatusPost: (statusPost: boolean) => void;
}) {
  const editing = draft.rounds;
  const cap = draft.asyncClaimsPerParticipant ?? editing;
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
              : draft.mode === "Async"
                ? "No rounds. A shared queue."
                : editing === null
                  ? "One per other track, set when the participants are fixed"
                  : countOf(editing + 1, "round")
          }
        />
        {draft.mode === "Async" ? null : (
          <ReviewRow
            label="Editing rounds"
            value={
              roundsErrorMessage
                ? roundsErrorMessage
                : editing === null
                  ? "One for each other track"
                  : countOf(editing, "editing round")
            }
          />
        )}
        <ReviewRow label="Seed round" value="Round 1. Each person seeds one track." />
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
                    tracks: draft.asyncExpectedSongs ?? data.event?.tracks ?? null,
                  })
          }
        />
        <ReviewRow label="Starter pack" value={packMessage[draft.packType]} />
        <ReviewRow label="Lock" value="The settings lock when you start the event." />
        <ReviewRow
          label={draft.mode === "Async" ? "Edit window" : "Round window"}
          value={`${draft.roundWindowHours} hours`}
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
      <ReadinessCheck
        readiness={readiness}
        draft={draft}
        eventExists={data.event !== null}
        onAction={onAction}
      />
      <ReviewExtras data={data} draft={draft} timezone={timezone} />
    </div>
  );
}

/** The pack DM the bot sends, as the setup review previews it. */
function packPreviewText(packType: EventDraft["packType"], formats: string[]): string | null {
  const template =
    packType === "Module template + samples"
      ? messages.pack.template
      : packType === "Samples only"
        ? messages.pack.samples
        : packType === "Reference track"
          ? messages.pack.reference
          : null;
  return template === null
    ? null
    : format(template, {
        filename: "pack.zip",
        formats: formats.map((item) => `.${item}`).join(", "),
      });
}

/** The warnings and the join preview that both review paths share. */
function ReviewExtras({
  data,
  draft,
  timezone,
}: {
  data: SetupData;
  draft: EventDraft;
  timezone?: string;
}) {
  const packPreview = packPreviewText(draft.packType, data.formats);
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
          maxMib={20}
          exampleTimezone={timezone}
          preview
          headingLevel={3}
          openSchedule={draft.scheduleVisibility === "Open"}
          exchangeRounds={draft.rounds ?? 0}
          handoffPolicy={draft.handoffPolicy}
          mode={draft.mode}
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
          onAction={onAction}
        />
      ) : null}
      {/* One section per wizard step; the labels match the step's fields,
          and one Edit jumps back to that step. */}
      <ReviewSection title="Basics" step={0} onEdit={onEdit}>
        <ReviewRow label="Event name" value={draft.name || "No name yet"} />
        <ReviewRow label="Event mode" value={draft.mode === "Async" ? "Queue" : "Rounds"} />
        {draft.mode !== "Async" ? (
          <>
            <ReviewRow
              label="Editing rounds"
              value={
                roundsErrorMessage
                  ? roundsErrorMessage
                  : (shownRounds
                      ? `${countOf(shownRounds, "editing round")} after the seed round` +
                        (derivedRounds !== null && draft.rounds === null
                          ? ` · from ${derivedRounds + 1} tracks`
                          : "")
                      : "One per seeded track, set when the participants are fixed") +
                    (shownRounds && shownRounds > 20 && draft.handoffPolicy === "Strict"
                      ? ". When everyone edits every round, the limit is 20. Let each person edit up to their claim cap for a longer event."
                      : "")
              }
            />
          </>
        ) : null}
        {hideRoundWindow && draft.mode !== "Async" ? null : (
          <ReviewRow
            label={draft.mode === "Async" ? "Claim window" : "Round window"}
            value={
              claimWindowError
                ? claimWindowError
                : draft.mode === "Async"
                  ? `${draft.claimWindowHours} hours`
                  : `${draft.roundWindowHours} hours from when the round opens`
            }
          />
        )}
        {draft.mode === "Async" && !hideRoundWindow ? (
          <ReviewRow
            label="Edit window"
            value={roundWindowError ?? `${draft.roundWindowHours} hours`}
          />
        ) : null}
        {draft.mode !== "Async" ? (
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
                (draft.asyncExpectedSongs === null
                  ? "From the seeded tracks"
                  : countOf(draft.asyncExpectedSongs, "expected track"))
              }
            />
            <ReviewRow
              label="Claim cap"
              value={
                claimCapError ??
                (draft.asyncClaimsPerParticipant
                  ? claimCapSentence({
                      cap: draft.asyncClaimsPerParticipant,
                      people: data.event?.participants ?? null,
                      tracks: draft.asyncExpectedSongs ?? data.event?.tracks ?? null,
                    })
                  : "From the seeded tracks")
              }
            />
            <ReviewRow
              label="Release time"
              value={
                releaseInvalid
                  ? RELEASE_FAILURE
                  : `${draft.asyncReleaseTime} ${timezone || draft.hostTimezone}, two batches`
              }
            />
            <ReviewRow
              label="Expiry protection"
              value={
                draft.expiryProtection === "strike_cooldown"
                  ? "Strike and cooldown"
                  : draft.expiryProtection === "cooldown_only"
                    ? "Cooldown only"
                    : draft.expiryProtection === "host_review"
                      ? "Host review"
                      : "None"
              }
            />
            <ReviewRow
              label="Re-offer after expiry"
              value={
                draft.reofferAfterExpiry === "never"
                  ? "Never"
                  : draft.reofferAfterExpiry === "after_cooldown"
                    ? "After cooldown"
                    : draft.reofferAfterExpiry === "last_resort"
                      ? "Last resort"
                      : "Host decides"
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
            <ReviewRow
              label="Accept late seeds"
              value={draft.asyncLateSeeds ? "Yes, with your review" : "No"}
            />
          </>
        )}
        <ReviewRow
          label="Schedule visibility"
          value={
            draft.scheduleVisibility === "Open" ? "Open (names visible)" : "Own assignments only"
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
        <ReviewRow label="Starter pack type" value={draft.packType} />
        <ReviewRow
          label="Track format"
          value={
            draft.packType === "Module template + samples"
              ? "From your starter file"
              : "The default formats"
          }
        />
      </ReviewSection>
      {draft.mode !== "Async" ? (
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

      <ReviewExtras data={data} draft={draft} timezone={timezone} />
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
