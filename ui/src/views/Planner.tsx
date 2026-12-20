import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import type { FillInReview, HandoverSheet, PlanData, PlanEditCandidate } from "../types";
import { HandoverSheetDialog } from "../HandoverSheet";
import {
  Button,
  Dialog,
  EmptyState,
  NoEventState,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import type { StatusTone } from "../components";
import { FillInLauncher, type FillInTarget } from "../FillInLauncher";
import { useTrackName } from "../trackNames";
import { Icon } from "../icons";
import { countOf, plural } from "../i18n";
import { formatInstant } from "../format";

/** The plan status chip. "Locked" never stands without its empty-cell count. */
export function planChip(input: {
  infeasible: boolean;
  noPlan: boolean;
  status: PlanData["status"];
  committed: boolean;
  holeCount: number;
}): { label: string; tone: StatusTone } {
  const { infeasible, noPlan, status, committed, holeCount } = input;
  if (infeasible) {
    return { label: "Infeasible", tone: "danger" };
  }
  if (noPlan) {
    return { label: status, tone: "muted" };
  }
  if (committed) {
    return holeCount > 0
      ? { label: `Locked · ${holeCount} empty spots`, tone: "warn" }
      : { label: "Locked", tone: "muted" };
  }
  return holeCount > 0
    ? { label: `Draft · ${holeCount} empty spots`, tone: "warn" }
    : { label: status, tone: "info" };
}

/**
 * The fix for a refused plan. The notice names the cause; the primary action
 * opens the control that changes it, not a rebuild that cannot.
 */
export function infeasibleFix(detail: string): { label: string; detail: string } {
  if (/claim cap|tracks to edit/i.test(detail)) {
    return {
      label: "Open participants",
      detail: "Raise the tracks to edit for the person named in the notice.",
    };
  }
  if (/Participation/i.test(detail)) {
    return {
      label: "Open participation settings",
      detail: 'Set Participation to "Gaps allowed" in Event setup.',
    };
  }
  return {
    label: "Open event setup",
    detail: "Change the setting named in the notice.",
  };
}

/**
 * What each mark in the matrix means. R01 shows the seed owner, so no host
 * can believe that a person edits their own seed.
 */
export function planLegend(canFillIn: boolean): string[] {
  return [
    "R01 shows who seeded the track. Each later cell is one turn.",
    "The group under a track number is the group that seeded it.",
    "An empty spot means that no person edits the track in that round.",
    ...(canFillIn
      ? [
          "A shuffle mark before a name means the person cannot finish that turn. Select the cell to appoint a fill-in.",
        ]
      : []),
    "A person never gets their own track or the same track twice.",
  ];
}

/**
 * The cells the Planner says are empty. The banner and the chip read this one
 * number: a committed plan counts its own gaps, and a draft counts the larger
 * of the plan tally and the lock check (MSW-285).
 */
export function plannerGapCount(data: {
  committed: boolean;
  gaps: number;
  lockCheck: { holes: unknown[] } | null;
}): number {
  const holes = data.lockCheck?.holes.length ?? 0;
  return data.committed ? data.gaps : Math.max(holes, data.gaps);
}

export function PlannerView({
  data,
  timezone,
  onAction,
  onGeneratePlan,
  onEditAssignment,
  onLoadCandidates,
  onLoadFillInReview,
  onAssignFillIn,
  onPassFillIn,
  onStartFillInList,
  onRepairGroups,
  onStartEvent,
  onRedactionChange,
  release,
  onLoadHandover,
  onExportHandover,
}: {
  data: PlanData;
  timezone?: string;
  onAction: (label: string) => void;
  onGeneratePlan: () => void;
  onEditAssignment: (
    round: number,
    trackCode: string,
    participantId: string,
    expectedVersion: number,
  ) => Promise<void>;
  onLoadCandidates: (round: number, trackCode: string) => Promise<PlanEditCandidate[]>;
  onLoadFillInReview: (trackCode: string, roundNo: number) => Promise<FillInReview>;
  onAssignFillIn: (
    trackCode: string,
    roundNo: number,
    participantId: string,
    dueAt?: number,
  ) => Promise<void>;
  onPassFillIn: (trackCode: string, roundNo: number) => Promise<void>;
  onStartFillInList?: (
    trackCode: string,
    roundNo: number,
    participantIds: string[],
  ) => Promise<void>;
  onRepairGroups: () => void;
  onStartEvent: (acceptEmptyCells?: boolean) => void;
  onRedactionChange: (active: boolean) => void;
  release?: { wave: number; at: number } | null;
  onLoadHandover: () => Promise<HandoverSheet>;
  onExportHandover: (format: "csv" | "html") => Promise<boolean>;
}) {
  // D-113: the host reads a track by its seed owner, never by its code.
  const track = useTrackName();
  // D-123: Hide names masks who edits what. The cell keeps its state and drops the name.
  const personName = (name: string) => (track.names.hidden ? "Person" : name);
  const [handoverOpen, setHandoverOpen] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "handover",
  );
  const [viewAsParticipant, setViewAsParticipant] = useState(
    () => new URLSearchParams(window.location.search).get("participant") === "1",
  );
  const [activeCell, setActiveCell] = useState<string | null>(null);
  const [confirmLock, setConfirmLock] = useState(false);
  const [confirmGapsLock, setConfirmGapsLock] = useState(false);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const [confirmRebuild, setConfirmRebuild] = useState(false);
  const [confirmRepair, setConfirmRepair] = useState(false);
  const [editCell, setEditCell] = useState<{
    round: number;
    trackCode: string;
  } | null>(() => {
    // A locked plan has no edit, so the review link cannot open one either.
    if (
      new URLSearchParams(window.location.search).get("dialog") !== "edit" ||
      data.status !== "Draft"
    ) {
      return null;
    }
    const cell = data.matrix[0]?.cells[0];
    return cell ? { round: cell.round, trackCode: cell.trackCode } : null;
  });
  const [editCandidate, setEditCandidate] = useState("");
  const [editError, setEditError] = useState("");
  const [editBusy, setEditBusy] = useState(false);
  // A pointer can fire a second click before React renders the busy state.
  const editSaving = useRef(false);
  const savedEditVersion = useRef<number | null>(null);
  const [fillInTarget, setFillInTarget] = useState<FillInTarget | null>(() => {
    if (new URLSearchParams(window.location.search).get("dialog") !== "fillin") {
      return null;
    }
    // Prefer a stranded holder cell; the gap is the fallback subject.
    for (const track of data.matrix) {
      for (const cell of track.cells) {
        if (cell.fillInAvailable && cell.participantId !== "") {
          return {
            trackCode: cell.trackCode,
            roundNo: cell.round + 2,
            holderName: personName(cell.participantName),
            holderState: cell.assignmentState,
            deadlineAt:
              data.event?.round === cell.round + 2 ? (data.event.roundDeadlineAt ?? null) : null,
          };
        }
      }
    }
    for (const track of data.matrix) {
      const cell = track.cells.find((entry) => entry.fillInAvailable && entry.participantId === "");
      if (cell) {
        return {
          trackCode: cell.trackCode,
          roundNo: cell.round + 2,
          holderName: null,
          holderState: null,
          deadlineAt:
            data.event?.round === cell.round + 2 ? (data.event.roundDeadlineAt ?? null) : null,
        };
      }
    }
    return null;
  });
  useEffect(() => {
    onRedactionChange(viewAsParticipant);
    return () => onRedactionChange(false);
  }, [onRedactionChange, viewAsParticipant]);
  const viewer = useMemo(() => {
    const cells = data.matrix.flatMap((track) => track.cells);
    return (
      cells.find((cell) => cell.participantId === "user-04") ??
      cells.find((cell) => cell.participantId.length > 0) ??
      null
    );
  }, [data.matrix]);
  const eligible = useMemo(
    () =>
      viewAsParticipant
        ? data.graph.edges.filter((edge) => edge.participantName === viewer?.participantName)
        : data.graph.edges,
    [data.graph.edges, viewAsParticipant, viewer],
  );
  const canEdit = data.status === "Draft" && !viewAsParticipant;
  // A fill-in can exist only in a running event. In a draft the cell action
  // is the plan edit.
  const canFillIn =
    !viewAsParticipant && (data.event?.stage === "Active" || data.event?.stage === "Paused");
  const editTrack = editCell
    ? data.matrix.find((track) => track.trackCode === editCell.trackCode)
    : undefined;
  const editTarget = editCell
    ? editTrack?.cells.find((cell) => cell.round === editCell.round)
    : undefined;
  const [editCandidates, setEditCandidates] = useState<PlanEditCandidate[]>([]);
  const [editCandidatesLoading, setEditCandidatesLoading] = useState(false);
  const matrixScrollRef = useRef<HTMLDivElement>(null);
  const [matrixOverflow, setMatrixOverflow] = useState(false);
  const [selectedGroup, setSelectedGroup] = useState<string | null>(() =>
    new URLSearchParams(window.location.search).get("group"),
  );

  useEffect(() => {
    if (!editCell) {
      setEditCandidates([]);
      setEditCandidate("");
      setEditError("");
      return;
    }
    let cancelled = false;
    setEditCandidate("");
    setEditError("");
    setEditCandidates([]);
    setEditCandidatesLoading(true);
    onLoadCandidates(editCell.round, editCell.trackCode)
      .then((candidates) => {
        if (!cancelled) {
          setEditCandidates(candidates);
          if (
            candidates.length > 0 &&
            new URLSearchParams(window.location.search).get("candidate") === "first"
          ) {
            setEditCandidate(candidates[0].participantId);
          }
        }
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setEditError(error instanceof Error ? error.message : String(error));
        }
      })
      .finally(() => {
        if (!cancelled) {
          setEditCandidatesLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [editCell, onLoadCandidates]);

  const editCandidateInfo = editCandidates.find(
    (candidate) => candidate.participantId === editCandidate,
  );
  const noSwap = !editCandidatesLoading && editCandidates.length === 0;

  function closeEdit() {
    if (editSaving.current) {
      return;
    }
    setEditCell(null);
    setEditError("");
  }
  const matrixRounds = data.matrix.reduce((most, track) => Math.max(most, track.cells.length), 0);

  useEffect(() => {
    const element = matrixScrollRef.current;
    if (!element) {
      return;
    }
    const measure = () => setMatrixOverflow(element.scrollWidth > element.clientWidth + 1);
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [data.matrix.length, matrixRounds]);

  useEffect(() => {
    if (viewAsParticipant) {
      setSelectedGroup(null);
    }
  }, [viewAsParticipant]);

  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("focus") === "cell") {
      document.querySelector<HTMLButtonElement>('[data-matrix-cell][tabindex="0"]')?.focus();
    }
  }, []);

  useEffect(() => {
    if (editCandidates.length > 0) {
      document.getElementById("edit-holder")?.focus();
    }
  }, [editCandidates]);

  if (data.status === "No event") {
    return (
      <div className="view">
        <PageHeader
          title="Schedule planner"
          description="The matrix and graph show every assignment. No owner, title, or comment is exposed before the reveal."
        />
        <NoEventState onOpenSetup={() => onAction("Open event setup")} />
      </div>
    );
  }

  if (data.event?.mode === "Queue") {
    const releaseLine = release
      ? `Batch ${release.wave} releases ${formatInstant(release.at, timezone)}.`
      : "The bot sends offers in daily batches.";
    return (
      <div className="view">
        <PageHeader
          title="Queue"
          description="This event uses the queue. People claim a track when they are ready."
        />
        <EmptyState
          icon="shuffle"
          title="The queue has no schedule"
          detail={`${releaseLine} The Queue page shows the batches, Stop the queue, and the reveal.`}
        />
      </div>
    );
  }

  const noPlan = data.status === "No plan";
  const infeasible = data.status === "Infeasible";
  // An infeasible plan has no rows: show an empty state, not a bare header,
  // and let the Groups card take the full width.
  const emptyMatrix = infeasible && data.matrix.length === 0;
  const selectedGroupCount = selectedGroup
    ? data.matrix.filter((track) => track.ownerGroup === selectedGroup).length
    : 0;
  const roundLabel = (round: number) => `R${String(round).padStart(2, "0")}`;
  // Phases in plain words: which rounds keep a track inside its seed group,
  // and from which round a track can go to anyone.
  const groupPhases = data.phases.filter((phase) => !phase.globalPool);
  const firstOpen = data.phases.find((phase) => phase.globalPool);
  const phaseRanges = groupPhases
    .map((phase) => {
      const start = phase.startRound + 2;
      return phase.rounds <= 1 ? `${start}` : `${start}–${start + phase.rounds - 1}`;
    })
    .join(", ");
  const phaseSummary =
    groupPhases.length === 0
      ? ""
      : `In ${groupPhases.length > 1 || phaseRanges.includes("–") ? "rounds" : "round"} ${phaseRanges}, a track stays inside the group that seeded it.` +
        (firstOpen ? ` From Round ${firstOpen.startRound + 2}, a track can go to anyone.` : "");

  // One roving tab stop over every interactive cell: edits, gaps, and
  // fill-ins. Arrows skip read-only cells in their direction.
  const interactiveCell = (trackIndex: number, roundIndex: number) => {
    const cell = data.matrix[trackIndex]?.cells[roundIndex];
    return Boolean(cell && !viewAsParticipant && ((canFillIn && cell.fillInAvailable) || canEdit));
  };
  const firstCell = (() => {
    for (let track = 0; track < data.matrix.length; track += 1) {
      for (let round = 0; round < (data.matrix[track]?.cells.length ?? 0); round += 1) {
        if (interactiveCell(track, round)) return `${track}-${round}`;
      }
    }
    return null;
  })();
  const tabStop =
    activeCell && interactiveCell(...(activeCell.split("-").map(Number) as [number, number]))
      ? activeCell
      : firstCell;

  function focusCell(key: string | null) {
    if (key) {
      document.querySelector<HTMLButtonElement>(`[data-matrix-cell="${key}"]`)?.focus();
    }
  }

  function moveMatrixFocus(
    event: ReactKeyboardEvent<HTMLButtonElement>,
    trackIndex: number,
    roundIndex: number,
  ) {
    const step = {
      ArrowUp: [-1, 0],
      ArrowDown: [1, 0],
      ArrowLeft: [0, -1],
      ArrowRight: [0, 1],
    }[event.key];
    if (!step) {
      return;
    }
    event.preventDefault();
    let track = trackIndex + step[0]!;
    let round = roundIndex + step[1]!;
    while (track >= 0 && track < data.matrix.length && round >= 0 && round < matrixRounds) {
      if (interactiveCell(track, round)) {
        focusCell(`${track}-${round}`);
        return;
      }
      track += step[0]!;
      round += step[1]!;
    }
  }

  const cellProps = (trackIndex: number, roundIndex: number) => {
    const key = `${trackIndex}-${roundIndex}`;
    return {
      "data-matrix-cell": key,
      tabIndex: key === tabStop ? 0 : -1,
      onFocus: () => setActiveCell(key),
      onKeyDown: (event: ReactKeyboardEvent<HTMLButtonElement>) =>
        moveMatrixFocus(event, trackIndex, roundIndex),
    };
  };

  const visibleWarnings = viewAsParticipant || infeasible ? [] : data.warnings;
  const warningNeedsAction = visibleWarnings.some((warning) => warning.severity !== "info");
  // A note is not a warning: the header says how many of each.
  const actionWarnings = visibleWarnings.filter((warning) => warning.severity !== "info").length;
  const noteCount = visibleWarnings.length - actionWarnings;
  const warningCount = [
    actionWarnings > 0 ? `${actionWarnings} ${plural(actionWarnings, "warning", "warnings")}` : "",
    noteCount > 0 ? `${noteCount} ${plural(noteCount, "note", "notes")}` : "",
  ]
    .filter(Boolean)
    .join(" · ");
  // MSW-217: the server names every empty cell. The Lock schedule button stays
  // disabled until the host fills or confirms them.
  const holes = data.lockCheck?.holes ?? [];
  const gapCount = plannerGapCount(data);
  const holeCount = gapCount;
  const namedHoles = holes
    .slice(0, 4)
    .map((hole) => `R${String(hole.round).padStart(2, "0")} ${track.name(hole.trackCode)}`);
  const restHoles = holeCount - namedHoles.length;
  const holeSummary =
    holeCount === 0
      ? ""
      : `${holeCount === 1 ? "1 cell is empty" : `${holeCount} cells are empty`}${
          namedHoles.length > 0 ? `: ${namedHoles.join(", ")}` : ""
        }${restHoles > 0 ? ` and ${restHoles} more` : ""}.`;
  // The independent plan check can also refuse a plan with no holes (a repeat
  // or a missing person). The primary stays disabled for every block.
  const lockBlocked =
    !data.committed && (holes.length > 0 || data.gaps > 0 || data.lockCheck !== null);
  const chip = planChip({
    infeasible,
    noPlan,
    status: data.status,
    committed: data.committed,
    holeCount,
  });
  const fix = infeasible ? infeasibleFix(data.warnings[0]?.detail ?? "") : null;

  return (
    <div className="view">
      <PageHeader
        title={viewAsParticipant ? "Participant view" : "Schedule planner"}
        description={
          viewAsParticipant
            ? "One participant's view of the schedule."
            : infeasible
              ? "The matrix shows the assignments that could be placed."
              : "The matrix and graph show every assignment."
        }
        actions={
          <div className="header-actions">
            {!viewAsParticipant && visibleWarnings.length > 0 ? (
              <>
                <StatusChip tone={warningNeedsAction ? "warn" : "info"}>{warningCount}</StatusChip>
                <a
                  className="warning-jump"
                  href="#warnings-title"
                  onClick={(event) => {
                    event.preventDefault();
                    const target = document.getElementById("warnings-title");
                    target?.focus({ preventScroll: true });
                    target?.scrollIntoView?.({ block: "start" });
                  }}
                >
                  Show warnings
                </a>
              </>
            ) : null}
            {viewAsParticipant ? null : <StatusChip tone={chip.tone}>{chip.label}</StatusChip>}
            <Button
              title="A printable sheet of the event state, for a co-host or a second computer."
              variant="secondary"
              icon="download"
              readOnlyAllowed
              onClick={() => setHandoverOpen(true)}
            >
              Handover sheet
            </Button>
            <Button
              variant="secondary"
              icon={viewAsParticipant ? "eye-off" : "users"}
              readOnlyAllowed
              onClick={() => setViewAsParticipant(!viewAsParticipant)}
            >
              {viewAsParticipant ? "Exit participant preview" : "Preview one participant's turns"}
            </Button>
          </div>
        }
      />

      {viewAsParticipant ? (
        <div className="banner banner--info" role="status">
          <Icon name="eye-off" size={20} />
          <div>
            <strong>Participant preview.</strong> This is not the participant app. Only this sample
            participant's assignments are visible. The participant app also shows dates.
            <span className="banner__meta">
              Sample participant: {viewer ? personName(viewer.participantName) : "none"}.
            </span>
          </div>
        </div>
      ) : null}

      <div className={`plan-summary${viewAsParticipant ? " plan-summary--participant" : ""}`}>
        <SummaryFact label="Rounds" value={String(data.totalRounds)} />
        <SummaryFact label="Tracks" value={String(data.tracks)} />
        <SummaryFact label="People" value={String(data.participants)} />
        {!viewAsParticipant ? (
          <SummaryFact label="Groups" value={String(data.groups.length)} />
        ) : null}
      </div>

      {holeCount > 0 && !viewAsParticipant ? (
        <div className="banner banner--warn" role="status">
          <Icon name="alert" size={20} />
          <div>
            <strong>
              {holeCount === 1 ? "1 assignment is empty." : `${holeCount} assignments are empty.`}
            </strong>{" "}
            {data.handoffPolicy === "Flexible"
              ? "A lower claim cap or a turn no one can take can leave an empty spot."
              : "A claim cap is lower than the round count. Each person gets the earliest rounds up to the cap."}{" "}
            {data.status === "Draft"
              ? "Lock with empty spots, or replace the draft."
              : `Fill ${holeCount === 1 ? "the empty spot" : "the empty spots"} in the open round by appointing a fill-in.`}
          </div>
        </div>
      ) : null}

      {!noPlan && !infeasible && !viewAsParticipant && !data.committed ? (
        <section className="plan-actionbar" aria-label="Plan actions">
          <div className="plan-actionbar__copy">
            <div className="plan-actionbar__heading">
              <strong>Draft schedule</strong>
              <span className="card__meta">Plan v{data.version}</span>
            </div>
            <span>
              {lockBlocked ? (
                holeCount > 0 ? (
                  <>
                    <strong>Lock schedule is unavailable.</strong> {holeSummary} Fill the empty
                    spots, or lock with empty spots and confirm what stays empty.
                  </>
                ) : (
                  <>
                    <strong>Lock schedule is unavailable.</strong> {data.lockCheck?.message} Fix the
                    plan before you lock.
                  </>
                )
              ) : (
                <>Locking fixes the schedule. No music file is shared.</>
              )}
            </span>
          </div>
          <div className="plan-actions">
            {data.warnings.some(
              (warning) => warning.id === "group-size-small" || warning.id === "group-size-unequal",
            ) ? (
              <Button variant="secondary" icon="users" onClick={() => setConfirmRepair(true)}>
                Repair groups…
              </Button>
            ) : null}
            <Button variant="secondary" icon="refresh" onClick={() => setConfirmReplace(true)}>
              Replace draft…
            </Button>
            {holeCount > 0 ? (
              <Button variant="secondary" icon="lock" onClick={() => setConfirmGapsLock(true)}>
                Lock with empty spots…
              </Button>
            ) : null}
            <Button
              variant="primary"
              icon="lock"
              disabled={lockBlocked}
              onClick={() => setConfirmLock(true)}
            >
              Lock schedule
            </Button>
          </div>
        </section>
      ) : null}

      {noPlan && !viewAsParticipant ? (
        <section className="planner-empty">
          <EmptyState
            icon="shuffle"
            title="No plan committed yet"
            detail="Generate a draft, inspect the matrix and graph, then lock the schedule. No music file is shared."
            action={
              <Button variant="primary" icon="shuffle" onClick={onGeneratePlan}>
                Generate plan
              </Button>
            }
          />
        </section>
      ) : null}

      {infeasible ? (
        <section className="infeasible-panel" role="alert">
          <span className="infeasible-panel__icon">
            <Icon name="alert" size={24} />
          </span>
          <div>
            <h2>{data.warnings[0]?.title ?? "This round cannot be filled"}</h2>
            <p>
              {data.warnings[0]?.detail ??
                "The planner cannot fill this round with the current pool."}
            </p>
            {data.warnings.length > 1 ? (
              <ul className="infeasible-panel__reasons">
                {data.warnings.slice(1).map((warning) => (
                  <li key={warning.id}>
                    <strong>{warning.title}</strong> {warning.detail}
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
          {viewAsParticipant ? null : (
            <div className="infeasible-panel__actions">
              {fix ? (
                <div className="infeasible-panel__action-copy">
                  <Button variant="primary" icon="settings" onClick={() => onAction(fix.label)}>
                    {fix.label}
                  </Button>
                  <span className="field-help">{fix.detail}</span>
                </div>
              ) : null}
              <div className="infeasible-panel__action-copy">
                <Button variant="secondary" icon="refresh" onClick={() => setConfirmRebuild(true)}>
                  Rebuild draft…
                </Button>
                <span className="field-help">
                  Rebuilds from everyone. Earlier rounds can change. The no-repeat rule still
                  applies.
                </span>
              </div>
            </div>
          )}
        </section>
      ) : null}

      {!noPlan ? (
        <div
          className={`planner-grid${
            viewAsParticipant ? " planner-grid--participant" : ""
          }${emptyMatrix ? " planner-grid--stacked" : ""}`}
        >
          <div className="planner-main">
            {emptyMatrix ? (
              <EmptyState
                icon="calendar"
                title="No assignments yet"
                detail="The matrix fills in when the plan can place every turn."
              />
            ) : (
              <section className="card matrix-card" aria-labelledby="matrix-title">
                <div className="card__header">
                  <div>
                    <div className="matrix-heading">
                      <h2 id="matrix-title">Assignment matrix</h2>
                      <span className="matrix-filter-status" role="status" aria-live="polite">
                        {!viewAsParticipant && selectedGroup
                          ? `Highlighting Group ${selectedGroup} · ${selectedGroupCount} tracks. Other tracks stay visible.`
                          : ""}
                      </span>
                    </div>
                    <p className="card__subtitle">
                      {viewAsParticipant
                        ? "Only the sample participant's assignments are visible."
                        : "Each cell is one turn, or an empty spot."}
                    </p>
                    {!viewAsParticipant ? (
                      // The matrix is the first object on the page, so the
                      // legend waits behind a disclosure (visual review,
                      // cycle 5). Every mark is plain in the cells too.
                      <details className="matrix-legend-disclosure">
                        <summary>What the marks mean</summary>
                        <ul className="matrix-legend" aria-label="Matrix marks">
                          {planLegend(canFillIn).map((line) => (
                            <li key={line}>{line}</li>
                          ))}
                          {phaseSummary ? <li>{phaseSummary}</li> : null}
                        </ul>
                      </details>
                    ) : null}
                    {canEdit ? (
                      <p className="field-help matrix-edit-help">
                        Select a cell to change who edits it. The two assignments in that round
                        swap, and the planner validates the result.
                      </p>
                    ) : null}
                    {!viewAsParticipant && data.groups.length > 0 ? (
                      <>
                        <div
                          className="group-filter"
                          role="group"
                          aria-label="Highlight tracks by owner group"
                        >
                          <button
                            type="button"
                            className="chip"
                            aria-pressed={selectedGroup === null}
                            onClick={() => setSelectedGroup(null)}
                          >
                            Every group
                          </button>
                          {data.groups.map((group) => (
                            <button
                              key={group.name}
                              type="button"
                              className="chip"
                              aria-pressed={selectedGroup === group.name}
                              onClick={() => setSelectedGroup(group.name)}
                            >
                              Group {group.name}
                            </button>
                          ))}
                        </div>
                      </>
                    ) : null}
                    {canEdit ? (
                      <p id="matrix-scroll-help" className="visually-hidden">
                        Scroll both axes. Tab to the first assignment cell. Use the arrow keys to
                        move between cells. Press Enter to edit the focused cell.
                      </p>
                    ) : viewAsParticipant ? (
                      <p id="matrix-scroll-help-readonly" className="visually-hidden">
                        Scroll both axes. This preview shows only the sample participant's
                        assignments.
                      </p>
                    ) : (
                      <p id="matrix-scroll-help-locked" className="visually-hidden">
                        Scroll both axes. This schedule is locked. The assignments are read-only.
                      </p>
                    )}
                  </div>
                </div>
                {matrixOverflow ? (
                  <p className="matrix-scroll-cue" role="status">
                    More rounds to the right. Scroll sideways.
                  </p>
                ) : null}
                <div
                  ref={matrixScrollRef}
                  className="matrix-scroll"
                  tabIndex={0}
                  role="group"
                  aria-labelledby="matrix-title"
                  aria-describedby={
                    canEdit
                      ? "matrix-scroll-help"
                      : viewAsParticipant
                        ? "matrix-scroll-help-readonly"
                        : "matrix-scroll-help-locked"
                  }
                  onKeyDown={(event) => {
                    if (
                      tabStop &&
                      event.target === event.currentTarget &&
                      ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(event.key)
                    ) {
                      event.preventDefault();
                      focusCell(tabStop);
                    }
                  }}
                >
                  <table className="matrix">
                    <caption className="visually-hidden">Track by round assignment matrix</caption>
                    <thead>
                      <tr>
                        <th scope="col">Track</th>
                        <th scope="col" className="matrix__seed-col">
                          R01<span className="visually-hidden"> seeds</span>
                          <span className="matrix__seed-tag" aria-hidden="true">
                            Seed
                          </span>
                        </th>
                        {Array.from({ length: matrixRounds }, (_, index) => (
                          <th scope="col" key={index}>
                            {roundLabel(index + 2)}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {data.matrix.map((row, trackIndex) => (
                        <tr
                          key={row.trackCode}
                          className={
                            !viewAsParticipant && selectedGroup && row.ownerGroup === selectedGroup
                              ? "matrix__row--match"
                              : undefined
                          }
                        >
                          <th scope="row">
                            <span className="visually-hidden">Track </span>
                            {trackIndex + 1}
                            {viewAsParticipant || !row.ownerGroup ? null : (
                              <small
                                className="matrix__group-name"
                                title={`Group ${row.ownerGroup}`}
                              >
                                Group {row.ownerGroup}
                              </small>
                            )}
                          </th>
                          <td className="matrix__seed-cell">
                            {viewAsParticipant ? (
                              <span className="matrix-blank">
                                <span aria-hidden="true">—</span>
                                <span className="visually-hidden">Seed owner hidden</span>
                              </span>
                            ) : (
                              <span
                                className="matrix__seed-owner"
                                title={
                                  track.names.hidden
                                    ? undefined
                                    : `Seeded by ${seedOwnerName(data, row.trackCode)}`
                                }
                              >
                                {track.names.hidden
                                  ? "Seed owner"
                                  : shortName(seedOwnerName(data, row.trackCode))}
                              </span>
                            )}
                          </td>
                          {row.cells.map((cell, roundIndex) => {
                            const mine = cell.participantId === viewer?.participantId;
                            return (
                              <td key={cell.round}>
                                {viewAsParticipant ? (
                                  mine ? (
                                    <span className="matrix-you">You</span>
                                  ) : (
                                    <span className="matrix-blank">
                                      <span aria-hidden="true">—</span>
                                      <span className="visually-hidden">No assignment</span>
                                    </span>
                                  )
                                ) : cell.participantId === "" ? (
                                  canFillIn && cell.fillInAvailable ? (
                                    <button
                                      type="button"
                                      className="matrix-gap matrix-gap--action"
                                      aria-haspopup="dialog"
                                      {...cellProps(trackIndex, roundIndex)}
                                      aria-label={`Empty spot: assign a fill-in for ${roundLabel(cell.round + 2)} ${track.name(cell.trackCode)}`}
                                      onClick={() =>
                                        setFillInTarget({
                                          trackCode: cell.trackCode,
                                          roundNo: cell.round + 2,
                                          holderName: null,
                                          holderState: null,
                                          deadlineAt:
                                            data.event?.round === cell.round + 2
                                              ? (data.event.roundDeadlineAt ?? null)
                                              : null,
                                        })
                                      }
                                    >
                                      Empty spot
                                    </button>
                                  ) : (
                                    <span className="matrix-gap" aria-label="Empty spot: no person">
                                      Empty spot
                                    </span>
                                  )
                                ) : canFillIn && cell.fillInAvailable ? (
                                  <button
                                    type="button"
                                    className="matrix-edit matrix-edit--fill-in"
                                    aria-haspopup="dialog"
                                    {...cellProps(trackIndex, roundIndex)}
                                    aria-label={`Assign a fill-in for ${roundLabel(cell.round + 2)} ${track.name(cell.trackCode)}, person ${personName(cell.participantName)}${cell.assignmentState ? `, ${cell.assignmentState}` : ""}`}
                                    onClick={() =>
                                      setFillInTarget({
                                        trackCode: cell.trackCode,
                                        roundNo: cell.round + 2,
                                        holderName: personName(cell.participantName),
                                        holderState: cell.assignmentState,
                                        deadlineAt:
                                          data.event?.round === cell.round + 2
                                            ? (data.event.roundDeadlineAt ?? null)
                                            : null,
                                      })
                                    }
                                  >
                                    <Icon name="shuffle" size={12} />
                                    {shortName(personName(cell.participantName))}
                                    <span className="visually-hidden">
                                      {" "}
                                      (no one can take it ·{" "}
                                      {cell.assignmentState ?? "needs someone"})
                                    </span>
                                  </button>
                                ) : canEdit ? (
                                  <button
                                    type="button"
                                    className="matrix-edit"
                                    aria-haspopup="dialog"
                                    {...cellProps(trackIndex, roundIndex)}
                                    aria-label={`Edit ${roundLabel(cell.round + 2)} ${track.name(cell.trackCode)}, edited by ${personName(cell.participantName)}`}
                                    title={personName(cell.participantName)}
                                    onClick={() =>
                                      setEditCell({
                                        round: cell.round,
                                        trackCode: cell.trackCode,
                                      })
                                    }
                                  >
                                    {shortName(personName(cell.participantName))}
                                    {shortName(personName(cell.participantName)) ===
                                    personName(cell.participantName) ? null : (
                                      <span className="visually-hidden">
                                        {" "}
                                        ({personName(cell.participantName)})
                                      </span>
                                    )}
                                  </button>
                                ) : (
                                  <span title={personName(cell.participantName)}>
                                    {shortName(personName(cell.participantName))}
                                    {shortName(personName(cell.participantName)) ===
                                    personName(cell.participantName) ? null : (
                                      <span className="visually-hidden">
                                        {" "}
                                        ({personName(cell.participantName)})
                                      </span>
                                    )}
                                  </span>
                                )}
                              </td>
                            );
                          })}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </section>
            )}

            <section className="card graph-card" aria-labelledby="graph-title">
              <div className="card__header">
                <div>
                  <h2 id="graph-title">
                    {data.committed
                      ? `Round ${data.graph.round + 2} graph`
                      : `Preview: Round ${data.graph.round + 2}`}
                  </h2>
                  <p className="card__subtitle">
                    {viewAsParticipant
                      ? "The sample participant's edge only."
                      : "Each edge is one assignment. Tracks stay anonymous."}
                  </p>
                </div>
              </div>
              <PlanGraph
                data={data}
                edges={eligible}
                participantView={viewAsParticipant}
                hidden={track.names.hidden}
              />
            </section>
          </div>

          {!viewAsParticipant ? (
            <aside className="planner-aside" aria-label="Planner details">
              {!viewAsParticipant ? (
                <section className="card groups-card" aria-labelledby="groups-title">
                  <div className="card__header">
                    <h2 id="groups-title">Groups</h2>
                    <span className="card__meta">{countOf(data.groups.length, "group")}</span>
                  </div>
                  {data.phases.length > 0 ? (
                    <section className="phase-list" aria-labelledby="phases-title">
                      <h3 id="phases-title">Rotation</h3>
                      <ol>
                        {data.phases.map((phase) => (
                          <li key={phase.index}>
                            <span>
                              Phase {phase.index + 1} · {roundLabel(phase.startRound + 2)}
                              {phase.rounds > 1
                                ? `–${roundLabel(phase.startRound + phase.rounds + 1)}`
                                : ""}
                            </span>
                            <span
                              className={
                                phase.globalPool ? "phase-list__pool" : "phase-list__local"
                              }
                            >
                              {phase.globalPool ? "Any group" : "Inside the seed group"}
                            </span>
                          </li>
                        ))}
                      </ol>
                      <p className="field-help">
                        A phase is a run of rounds with one rule for where a track can go. In phase
                        1, a track stays inside the group that seeded it.{" "}
                        {data.event?.rotation === "Track pools"
                          ? "Each later phase moves each track pool one group forward."
                          : data.event?.rotation === "Merge/re-split"
                            ? "Later phases merge the groups and split them again. Each person keeps their own track in their group."
                            : "Each later phase moves each person one group forward."}{" "}
                        No one gets the same track twice.
                      </p>
                    </section>
                  ) : null}
                  <ul className="group-list">
                    {data.groups.map((group) => (
                      <li key={group.name}>
                        <span className="group-list__name">Group {group.name}</span>
                        <span className="group-list__meta">
                          {countOf(group.size, "person", "people")},{" "}
                          {countOf(group.tracks, "track")}
                        </span>
                        {track.names.hidden ? null : (
                          <ul
                            className="group-list__people"
                            aria-label={`People in group ${group.name}`}
                          >
                            {group.participants.map((name) => (
                              <li key={name}>{name}</li>
                            ))}
                          </ul>
                        )}
                        {track.names.hidden ? null : (
                          <details className="group-list__tracks">
                            <summary>Tracks</summary>
                            <p>{group.trackCodes.map((code) => track.Name(code)).join(", ")}</p>
                          </details>
                        )}
                      </li>
                    ))}
                  </ul>
                  <p className="field-help">Participants never see group names or membership.</p>
                </section>
              ) : null}
            </aside>
          ) : null}
        </div>
      ) : null}

      {/* Warnings sit under the matrix: the header chip ("2 warnings") names
          them, and the host scrolls to them after reading a cell. */}
      {!noPlan && visibleWarnings.length > 0 ? (
        <PlanWarnings
          warnings={visibleWarnings}
          canEdit={canEdit}
          onRepairGroups={() => setConfirmRepair(true)}
        />
      ) : null}

      {editCell ? (
        <Dialog
          title={`Change who edits in Round ${editCell.round + 2}`}
          initialFocusId="edit-holder"
          onClose={closeEdit}
          closeDisabled={editBusy}
          busy={editBusy}
          footer={
            <>
              <Button id="edit-cancel" variant="secondary" disabled={editBusy} onClick={closeEdit}>
                Cancel
              </Button>
              {noSwap ? (
                <Button
                  variant="primary"
                  icon="refresh"
                  disabled={editBusy}
                  onClick={() => {
                    setEditCell(null);
                    setConfirmReplace(true);
                  }}
                >
                  Replace draft
                </Button>
              ) : null}
              <Button
                variant={noSwap ? "secondary" : "primary"}
                aria-busy={editBusy}
                describedBy={
                  noSwap
                    ? "edit-no-swap-help"
                    : editCandidates.length > 0 && editCandidate.length === 0
                      ? "edit-save-help"
                      : undefined
                }
                disabled={
                  editBusy ||
                  editCandidatesLoading ||
                  !editTarget ||
                  editCandidates.length === 0 ||
                  editCandidate.length === 0
                }
                onClick={async () => {
                  if (
                    !editCell ||
                    !editCandidate ||
                    editSaving.current ||
                    savedEditVersion.current === data.version
                  ) {
                    return;
                  }
                  editSaving.current = true;
                  setEditBusy(true);
                  setEditError("");
                  try {
                    await onEditAssignment(
                      editCell.round,
                      editCell.trackCode,
                      editCandidate,
                      data.version,
                    );
                    savedEditVersion.current = data.version;
                    setEditCell(null);
                  } catch (error) {
                    setEditError(error instanceof Error ? error.message : String(error));
                  } finally {
                    editSaving.current = false;
                    setEditBusy(false);
                  }
                }}
              >
                {editBusy ? "Saving…" : "Save change"}
              </Button>
            </>
          }
        >
          {editTarget ? (
            <>
              <p>
                {track.Name(editCell.trackCode)} in Round {editCell.round + 2} is edited by{" "}
                <strong>{personName(editTarget.participantName)}</strong>. Choose a new person. The
                two people swap tracks in this round.
              </p>
              {editCandidatesLoading ? (
                <p className="dialog__meta" role="status">
                  Checking which people can take this track…
                </p>
              ) : editCandidates.length === 0 ? (
                <p className="dialog__meta" id="edit-no-swap-help">
                  No person in this round can take this track without breaking a rule. Close this
                  dialog to keep the person who edits it, or replace the draft to change the
                  structure.
                </p>
              ) : (
                <label className="field">
                  <span className="dialog__label">New person</span>
                  <select
                    id="edit-holder"
                    className="input"
                    value={editCandidate}
                    onChange={(event) => setEditCandidate(event.target.value)}
                  >
                    <option value="">Choose a person</option>
                    {editCandidates.map((candidate, index) => (
                      <option key={candidate.participantId} value={candidate.participantId}>
                        {track.names.hidden ? `Person ${index + 1}` : candidate.participantName}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {editCandidates.length > 0 && editCandidate.length === 0 ? (
                <p className="dialog__meta" id="edit-save-help">
                  Choose a person to save the change.
                </p>
              ) : null}
              {editCandidateInfo ? (
                <p className="dialog__meta" aria-live="polite">
                  After the swap: {personName(editCandidateInfo.participantName)} takes{" "}
                  {track.name(editCell.trackCode)}; {personName(editTarget.participantName)} takes{" "}
                  {track.name(editCandidateInfo.currentTrack)}.
                </p>
              ) : null}
              <p className="dialog__meta">
                The planner blocks an own track, the same track twice, or two people on one track.
                The change creates plan v{data.version + 1} and an audit entry. No offers are sent
                and no one is marked as seen.
              </p>
              {editBusy ? (
                <p className="visually-hidden" role="status">
                  Saving the assignment.
                </p>
              ) : null}
              {editError ? (
                <p className="dialog__error" role="alert">
                  {editError}
                </p>
              ) : null}
            </>
          ) : (
            <p className="dialog__error" role="alert">
              That assignment is no longer in the plan. Reload the planner.
            </p>
          )}
        </Dialog>
      ) : null}

      {confirmReplace ? (
        <Dialog
          title="Replace this draft?"
          onClose={() => setConfirmReplace(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmReplace(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="refresh"
                onClick={() => {
                  setConfirmReplace(false);
                  onGeneratePlan();
                }}
              >
                Replace draft
              </Button>
            </>
          }
        >
          <p>
            The current draft is discarded. The new draft uses the same people and rules with a new
            seed, so the matrix can change. Review it before you lock.
          </p>
        </Dialog>
      ) : null}

      {confirmRepair ? (
        <Dialog
          title="Repair the groups?"
          onClose={() => setConfirmRepair(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmRepair(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="users"
                onClick={() => {
                  setConfirmRepair(false);
                  onRepairGroups();
                }}
              >
                Repair groups
              </Button>
            </>
          }
        >
          <p>
            The draft is regenerated with the same people and rules, and the matrix can change.
            Review it before you lock.
          </p>
        </Dialog>
      ) : null}

      {confirmRebuild ? (
        <Dialog
          title="Rebuild this draft?"
          onClose={() => setConfirmRebuild(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmRebuild(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="shuffle"
                onClick={() => {
                  setConfirmRebuild(false);
                  onGeneratePlan();
                }}
              >
                Rebuild draft
              </Button>
            </>
          }
        >
          <p>
            The current draft is discarded. The new draft uses everyone and a new seed, so earlier
            rounds can change. Review the matrix before you lock it.
          </p>
          <p className="field-help">
            The no-repeat and no-own-track rules still apply. No offers are sent and no one is
            marked as having seen a track.
          </p>
        </Dialog>
      ) : null}

      {confirmLock ? (
        <Dialog
          title="Lock this schedule?"
          onClose={() => setConfirmLock(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmLock(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="lock"
                onClick={() => {
                  setConfirmLock(false);
                  onStartEvent();
                }}
              >
                Lock schedule
              </Button>
            </>
          }
        >
          <p>
            Locking fixes the schedule. It does not open Round 2: use Open Round 2 on Mission
            control when you are ready, and the first offers go out then.
          </p>
          <p className="field-help">
            No music file is posted.{" "}
            {data.event?.openSchedule
              ? "Everyone can already see who edits which track. Locking does not reveal an owner, a track title, or a comment."
              : "Locking does not reveal an owner, a track title, or a comment."}
          </p>
        </Dialog>
      ) : null}

      {confirmGapsLock ? (
        <Dialog
          title="Lock with empty spots?"
          onClose={() => setConfirmGapsLock(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmGapsLock(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="lock"
                onClick={() => {
                  setConfirmGapsLock(false);
                  onStartEvent(true);
                }}
              >
                Lock with {holeCount} {holeCount === 1 ? "empty spot" : "empty spots"}
              </Button>
            </>
          }
        >
          <p>
            {holeCount === 1
              ? "One planned spot stays empty."
              : `${holeCount} planned spots stay empty.`}{" "}
            No participant gets a turn here. These turns do not happen.
          </p>
          <ul className="lock-holes">
            {holes.map((hole) => (
              <li key={`${hole.round}-${hole.trackCode}`}>
                Round {hole.round}, {track.name(hole.trackCode)}
              </li>
            ))}
          </ul>
          <p className="field-help">
            Fill the spots with a manual edit, or replace the draft, to give every cell a person.
            The audit log records the empty spots that you confirm.
          </p>
        </Dialog>
      ) : null}

      {fillInTarget ? (
        <FillInLauncher
          key={`${fillInTarget.trackCode}-${fillInTarget.roundNo}`}
          target={fillInTarget}
          flow={data.event?.fillInFlow ?? "host_appoints"}
          timezone={timezone}
          editWindowHours={data.event?.fillInWindowHours ?? 24}
          claimWindowHours={data.event?.fillInClaimWindowHours ?? 6}
          onLoadReview={onLoadFillInReview}
          onOffer={async (participantId, dueAt) => {
            await onAssignFillIn(
              fillInTarget.trackCode,
              fillInTarget.roundNo,
              participantId,
              dueAt,
            );
          }}
          onStartList={async (participantIds) => {
            if (!onStartFillInList) {
              throw new Error("The ordered list is not available.");
            }
            await onStartFillInList(fillInTarget.trackCode, fillInTarget.roundNo, participantIds);
          }}
          onClose={() => setFillInTarget(null)}
          onPassUnchanged={async () => {
            await onPassFillIn(fillInTarget.trackCode, fillInTarget.roundNo);
          }}
        />
      ) : null}
      <HandoverSheetDialog
        open={handoverOpen}
        onClose={() => setHandoverOpen(false)}
        onLoad={onLoadHandover}
        onExport={onExportHandover}
      />
    </div>
  );
}

function PlanWarnings({
  warnings,
  canEdit,
  onRepairGroups,
}: {
  warnings: PlanData["warnings"];
  canEdit: boolean;
  onRepairGroups: () => void;
}) {
  return (
    <section className="card plan-warnings" aria-labelledby="warnings-title">
      <div className="card__header">
        <h2 id="warnings-title" tabIndex={-1}>
          Planner warnings
        </h2>
      </div>
      <div className="warnings">
        {warnings.map((warning) => (
          <div className={`warning warning--${warning.severity}`} key={warning.id}>
            <Icon
              name={
                warning.severity === "danger"
                  ? "alert"
                  : warning.severity === "warn"
                    ? "clock"
                    : "help"
              }
              size={18}
            />
            <div>
              <strong>
                <span className="visually-hidden">
                  {warning.severity === "danger"
                    ? "Danger: "
                    : warning.severity === "warn"
                      ? "Warning: "
                      : "Info: "}
                </span>
                {warning.title}
              </strong>
              <p>{warning.detail}</p>
              {canEdit && warning.id.startsWith("group-") ? (
                <Button variant="secondary" icon="users" onClick={onRepairGroups}>
                  Repair groups…
                </Button>
              ) : null}
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}

function SummaryFact({
  label,
  value,
  highlight = false,
}: {
  label: string;
  value: string;
  highlight?: boolean;
}) {
  return (
    <div className={`summary-fact ${highlight ? "summary-fact--highlight" : ""}`}>
      <span className="summary-fact__value">{value}</span>
      <span className="summary-fact__label">{label}</span>
    </div>
  );
}

function PlanGraph({
  data,
  edges,
  participantView,
  hidden = false,
}: {
  data: PlanData;
  edges: PlanData["graph"]["edges"];
  participantView: boolean;
  /** D-123: Hide names shows "Person 1", not a name. */
  hidden?: boolean;
}) {
  if (edges.length === 0) {
    return (
      <p className="empty-graph">
        {data.status === "Infeasible"
          ? "No graph is drawn for a refused round."
          : "No assignments to draw."}
      </p>
    );
  }
  const height = Math.max(180, edges.length * 34 + 54);
  const tracks = unique(edges.map((edge) => edge.trackCode));
  const people = unique(edges.map((edge) => edge.participantName)).sort((left, right) =>
    left.localeCompare(right),
  );
  const trackY = new Map(tracks.map((track, index) => [track, 28 + index * 30]));
  // The graph names no owner: a track reads by its matrix row number.
  const trackNo = (code: string) =>
    `Track ${data.matrix.findIndex((row) => row.trackCode === code) + 1}`;
  const personY = new Map(people.map((person, index) => [person, 28 + index * 30]));

  return (
    <div className="graph-wrap">
      <svg
        viewBox={`0 0 720 ${height}`}
        role="img"
        aria-labelledby="graph-figure-title graph-figure-desc"
        className="plan-graph"
        preserveAspectRatio="xMidYMid meet"
      >
        <title id="graph-figure-title">Round {data.graph.round + 2} assignment graph</title>
        <desc id="graph-figure-desc">
          Tracks on the left connect to the participants who edit them in this round. The graph does
          not show owners or group membership.{" "}
          {participantView
            ? "The matrix above shows only the sample participant's assignments."
            : "The assignment matrix above lists every track and person pair."}
        </desc>
        {edges.map((edge) => (
          <g key={`${edge.trackCode}-${edge.participantName}`}>
            <line
              x1="154"
              y1={trackY.get(edge.trackCode) ?? 0}
              x2="516"
              y2={personY.get(edge.participantName) ?? 0}
              className={`graph-edge ${participantView ? "graph-edge--you" : ""}`}
            />
            <circle cx="154" cy={trackY.get(edge.trackCode) ?? 0} r="2.5" className="graph-node" />
            <circle
              cx="516"
              cy={personY.get(edge.participantName) ?? 0}
              r="2.5"
              className="graph-node"
            />
          </g>
        ))}
        {tracks.map((track) => (
          <text
            key={track}
            x="144"
            y={(trackY.get(track) ?? 0) + 4}
            textAnchor="end"
            className="graph-label"
          >
            {trackNo(track)}
          </text>
        ))}
        {people.map((person, index) => (
          <text key={person} x="526" y={(personY.get(person) ?? 0) + 4} className="graph-label">
            <title>{hidden ? `Person ${index + 1}` : person}</title>
            {participantView ? "You" : hidden ? `Person ${index + 1}` : shortName(person)}
          </text>
        ))}
        <text x="24" y="16" className="graph-caption">
          Track
        </text>
        <text x="620" y="16" className="graph-caption">
          Person, Round {data.graph.round + 2}
        </text>
        <line x1="154" y1="26" x2="154" y2={height - 18} className="graph-rail" />
        <line x1="516" y1="26" x2="516" y2={height - 18} className="graph-rail" />
      </svg>
      <p className="graph-legend">
        <span className="graph-legend__line" /> The graph does not name a track owner.
      </p>
    </div>
  );
}

function unique(values: string[]): string[] {
  return Array.from(new Set(values));
}

function shortName(name: string): string {
  return name.split(/\s+/)[0] ?? name;
}

function seedOwnerName(data: PlanData, trackCode: string): string {
  return data.seedOwners.find((owner) => owner.trackCode === trackCode)?.ownerName ?? "—";
}

export function PlannerSkeleton() {
  return (
    <div className="view" role="status" aria-busy="true" aria-label="Loading schedule planner">
      <span className="visually-hidden">Loading schedule planner</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="130px" height={12} />
          <Skeleton width="460px" height={44} className="skeleton--title" />
          <Skeleton width="min(100%, 620px)" height={16} />
        </div>
      </div>
      <div className="plan-summary">
        {Array.from({ length: 5 }, (_, index) => (
          <Skeleton key={index} width="100%" height={72} />
        ))}
      </div>
      <div className="planner-grid">
        <div className="planner-main">
          <Skeleton width="100%" height={360} />
          <Skeleton width="100%" height={300} />
        </div>
        <aside className="planner-aside">
          <Skeleton width="100%" height={240} />
          <Skeleton width="100%" height={220} />
        </aside>
      </div>
    </div>
  );
}
