import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type { AddPersonCheck, MemberOption, NudgeResult, PeopleData, PersonRow } from "../types";
import {
  Button,
  Dialog,
  EmptyState,
  NoEventState,
  Field,
  ZonedDateTimeInput,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { PersonPicker } from "../components/PersonPicker";
import { AlbumCompareDialog } from "../components/CompareDialog";
import { Icon } from "../icons";
import {
  formatDate,
  formatDay,
  formatInstant,
  nowSecs,
  formatZonedField,
  zonedEpoch,
} from "../format";
import {
  STATUS_FILTERS,
  type ShownStatus,
  matchesStatus,
  shownStatus,
  statusCounts,
  statusLegend,
  statusTone,
} from "../peopleStatus";
import { exportPeopleCsv, resolveBotMember } from "../data/client";
import {
  addSeedForParticipant,
  cancelRestore as cancelRestoreInvite,
  claimForParticipant,
  extendForParticipant,
  linkAccounts,
  removeParticipant,
  skipForParticipant,
  unlinkAccounts,
} from "../data/client";
import { pickFile } from "../pick";
import { messages } from "../i18n";
import { closeVerb, joinCard } from "./mission/phase";
import { BanDialog } from "./Blocks";
import { capWords, claimCapColumnValue, claimCapSentence } from "../components/claimCap";
import { cycleOf, useTrackName } from "../trackNames";

/**
 * The most tracks one person can edit. The event states its own cap: the
 * queue claim cap, or one turn for each classic editing round (MSW-285).
 */
export function claimCapLimit(event: PeopleData["event"]): number {
  return event?.claimCap ?? 20;
}

/** D-125: away dates are offered only before the roster lock. */
export function awayOffered(event: PeopleData["event"]): boolean {
  return event?.mode !== "Queue" && ["Setup", "Join phase"].includes(event?.stage ?? "");
}

/** The cap the people view shows: the stored cap, never above the editing rounds. */
export function shownClaimCap(
  row: Pick<PersonRow, "maxHandoffs">,
  event: PeopleData["event"],
): number {
  return Math.min(row.maxHandoffs, claimCapLimit(event));
}

/** The People status in the shared chip tones: Ready rests neutral. */
export function chipTone(status: ShownStatus): "muted" | "info" | "warn" {
  const tone = statusTone(status);
  return tone === "neutral" ? "muted" : tone;
}

export function PeopleView({
  data,
  onAction,
  onSetPaused,
  onSetClaimCap,
  onLeaveChange,
  onRestoreRemoved,
  onCarryFillIn,
  onAddAvailability,
  onRemoveAvailability,
  onAddFile,
  onNudge,
  onNudgeNeeding,
  onCheckAddPerson,
  onAddPerson,
  onRosterChanged,
  onOpenSettings,
  onRefresh,
  timezone,
  queueStopped = false,
  queueDone = false,
}: {
  data: PeopleData;
  onAction: (label: string) => void;
  onSetPaused: (userId: string, paused: boolean) => void;
  /** MSW-237: raise one claim cap after a strict plan is refused. */
  onSetClaimCap?: (userId: string, claimCap: number) => Promise<void>;
  /** D-051: true marks the person as left; false asks them back. */
  onLeaveChange?: (userId: string, leave: boolean) => Promise<void> | void;
  /** D-127: bring a removed person back to the active roster. */
  onRestoreRemoved?: (userId: string) => Promise<void> | void;
  /** MSW-219: carry a stranded track into the fill-in flow. */
  onCarryFillIn?: (target: {
    trackCode: string;
    roundNo: number;
    holderName?: string | null;
    holderState?: string | null;
    deadlineAt?: number | null;
  }) => void;
  onAddAvailability: (
    participantId: string,
    startsAt: number,
    endsAt: number,
    note: string,
  ) => void;
  onRemoveAvailability: (id: string) => void;
  /** MSW-201: add a file for a person who cannot send it. */
  onAddFile?: (participantId: string, path: string) => Promise<void>;
  /** MSW-246: one nudge for the turn a person holds now. */
  onNudge?: (userId: string) => Promise<NudgeResult>;
  /** MSW-246: one action for every person who needs a nudge now. */
  onNudgeNeeding?: () => Promise<number>;
  /** MSW-246: the plan re-check before the host adds a person. */
  onCheckAddPerson?: (userId: string, name: string) => Promise<AddPersonCheck>;
  /** Add a person on their behalf, with an optional seed file. */
  onAddPerson?: (userId: string, name: string, seedPath?: string) => Promise<void>;
  /** The host changed the roster; keep the shell's copy and totals in step. */
  onRosterChanged?: (next: PeopleData) => void;
  /** D-125: the blocked row points to the block list in Settings. */
  onOpenSettings?: () => void;
  /** Reload the roster after a bot-driven change. */
  onRefresh?: () => void;
  timezone?: string;
  /** D-126: a stopped queue sends no more offers, so a lost track stays out. */
  queueStopped?: boolean;
  /** R10: a done queue sends no more offers either. */
  queueDone?: boolean;
}) {
  const [rows, setRows] = useState<PersonRow[]>(data.rows);
  const [query, setQuery] = useState("");
  const [role, setRole] = useState("all");
  const [status, setStatus] = useState("all");
  /** The delivery-risk filter that the warning banner turns on. */
  const [riskOnly, setRiskOnly] = useState(false);
  const [menuFor, setMenuFor] = useState<string | null>(() => {
    if (new URLSearchParams(window.location.search).get("menu") !== "first") {
      return null;
    }
    return data.rows[0]?.id ?? null;
  });
  const [leaveFor, setLeaveFor] = useState<{
    row: PersonRow;
    leave: boolean;
    step: 1 | 2;
  } | null>(() => {
    const dialog = new URLSearchParams(window.location.search).get("dialog");
    if (dialog !== "leave" && dialog !== "restore") {
      return null;
    }
    // D-127/R12: after the reveal the engine refuses a restore, and leave and
    // remove are dead too, so the links open no dialog.
    if (restoreRefusal(data.event) !== null) {
      return null;
    }
    const rows = data.rows;
    const person = new URLSearchParams(window.location.search).get("person");
    let row =
      dialog === "restore"
        ? (rows.find((entry) => entry.status === "Left") ?? rows[0])
        : (rows.find((entry) => entry.status !== "Left") ?? rows[0]);
    if (dialog === "leave" && person === "fillin") {
      row = rows.find((entry) => entry.role === "Fill-in" && entry.status !== "Left") ?? row;
    }
    return row ? { row, leave: dialog === "leave", step: 1 } : null;
  });
  const [restoreRemovedFor, setRestoreRemovedFor] = useState<PersonRow | null>(null);
  const [awayFor, setAwayFor] = useState<PersonRow | null>(() =>
    new URLSearchParams(window.location.search).get("dialog") === "away" && awayOffered(data.event)
      ? (data.rows[0] ?? null)
      : null,
  );
  const [awayStart, setAwayStart] = useState(() => formatZonedField(nowSecs() + 86_400, timezone));
  const [awayEnd, setAwayEnd] = useState(() => formatZonedField(nowSecs() + 2 * 86_400, timezone));
  const [awayNote, setAwayNote] = useState("");
  const [awayError, setAwayError] = useState<string | null>(null);
  const awayState: "available" | "closed" | "none" =
    data.event?.mode === "Queue" ? "none" : awayOffered(data.event) ? "available" : "closed";
  const canChangeClaimCap =
    // A queue's cap is the event cap in Setup, not a person's number.
    data.event?.mode !== "Queue" &&
    Boolean(onSetClaimCap) &&
    (["Setup", "Join phase", "Schedule review"].includes(data.event?.stage ?? "") ||
      // A paused signup still takes a host cap change.
      (data.event?.stage === "Paused" && data.event.seedRoundOpen === true));
  const [unlinkFor, setUnlinkFor] = useState<PersonRow | null>(null);
  const [claimFor, setClaimFor] = useState<PersonRow | null>(() =>
    new URLSearchParams(window.location.search).get("dialog") === "claim"
      ? (data.rows[0] ?? null)
      : null,
  );
  const [claimValue, setClaimValue] = useState(() =>
    new URLSearchParams(window.location.search).get("dialog") === "claim" && data.rows[0]
      ? String(shownClaimCap(data.rows[0], data.event))
      : "",
  );
  const [claimError, setClaimError] = useState<string | null>(null);
  const capLimit = claimCapLimit(data.event);
  // A strict plan gives every person one track per round: the engine clamps
  // to that floor, so the dialog must not offer less.
  const capFloor =
    data.event?.mode !== "Queue" && data.event?.handoffPolicy === "Strict"
      ? Math.max(1, Math.min(data.event?.exchangeRounds ?? 1, capLimit))
      : 1;

  // MSW-116: the two host actions that act on a person, not on a turn.
  const [skipTarget, setSkipTarget] = useState<PersonRow | null>(null);
  const [compareFor, setCompareFor] = useState<PersonRow | null>(null);
  const [personDialog, setPersonDialog] = useState<{
    kind: "remove" | "link";
    row: PersonRow;
  } | null>(() => {
    const params = new URLSearchParams(window.location.search);
    const kind = params.get("dialog");
    if (kind !== "remove" && kind !== "link") {
      return null;
    }
    // R12/R13: the engine refuses removal, a link, and a file after the
    // reveal, so the links open no dead dialog.
    if (restoreRefusal(data.event) !== null) {
      return null;
    }
    const id = params.get("person");
    const row = id ? data.rows.find((entry) => entry.id === id) : data.rows[0];
    if (!row || row.status === "Left" || row.status === "Removed") {
      return null;
    }
    return { kind, row };
  });
  // D-110: the ban carries the row; the dialog asks the scope and the credit.
  const [banFor, setBanFor] = useState<PersonRow | null>(() => {
    const params = new URLSearchParams(window.location.search);
    if (params.get("dialog") !== "ban") {
      return null;
    }
    const id = params.get("person");
    const row = id ? data.rows.find((entry) => entry.id === id) : data.rows[0];
    return row && row.status !== "Left" && row.status !== "Removed" ? row : null;
  });
  const [removeReason, setRemoveReason] = useState("");
  const [linkTarget, setLinkTarget] = useState("");
  const [personBusy, setPersonBusy] = useState(false);
  const [personError, setPersonError] = useState<string | null>(null);
  // A row action runs without a dialog, so its failure stays on that row.
  const [rowError, setRowError] = useState<{ id: string; text: string } | null>(null);
  const [leaveBusy, setLeaveBusy] = useState(false);
  const [leaveError, setLeaveError] = useState<string | null>(null);

  // D-113: a track reads as its seed owner, "Mira's seed". The one
  // screen-sharing switch masks every seed owner as "a track".
  const track = useTrackName();
  const hideNames = track.names.hidden;
  // D-126: while paused every deadline waits, so a due time reads as on hold.
  const paused = data.event?.stage === "Paused";
  // D-127: a restore before the roster lock returns through the signup path.
  // R10: a queue in Schedule review is still before its lock.
  const preLock =
    data.event?.stage === "Setup" ||
    data.event?.stage === "Join phase" ||
    (data.event?.stage === "Schedule review" && data.event.mode === "Queue") ||
    (data.event?.stage === "Paused" && data.event.seedRoundOpen === true);
  const [addOpen, setAddOpen] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "add-person",
  );
  const [picked, setPicked] = useState<MemberOption | null>(null);
  const [seedPath, setSeedPath] = useState<string | null>(null);
  // R4 S7: a queue starts with one participant per track, so the seed is required.
  const seedRequired = data.event?.stage === "Schedule review" && data.event.mode === "Queue";
  const [addCheck, setAddCheck] = useState<AddPersonCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const nudgeCount = rows.filter((row) => row.nudge.allowed).length;
  const addRefusal = addPersonRefusal(data.event);
  // D-127: Restore is dead after the reveal, so no row offers it.
  const restoreRefusalNow = restoreRefusal(data.event);
  const canRestoreRemoved = onRestoreRemoved !== undefined && restoreRefusalNow === null;
  // R10: after the reveal the legend must not promise a return.
  const legend = statusLegend(restoreRefusalNow !== null);
  const excludedPeople = useMemo(
    () =>
      new Map(
        rows.map((row) => [
          row.id,
          row.status === "Left"
            ? restoreRefusalNow
              ? "Left the event. The event is revealed."
              : "Left the event. Use Restore on their row."
            : row.status === "Removed"
              ? "Removed from the event."
              : "Already in this event.",
        ]),
      ),
    [rows, restoreRefusalNow],
  );
  // MSW-116: the second account is a person account. The engine links two
  // members of the event, so the picker lists those and the host types no id.
  const linkCandidates = personDialog
    ? rows.filter(
        (entry) =>
          entry.id !== personDialog.row.id &&
          entry.status !== "Left" &&
          entry.status !== "Removed" &&
          !entry.linkedName,
      )
    : [];
  const confirmRefusal = adding
    ? "The person is being added."
    : checking
      ? "The plan is being checked."
      : !picked
        ? "Choose a person first."
        : addCheck && !addCheck.allowed
          ? addCheck.reason
          : !addCheck
            ? "The plan check has not finished."
            : seedRequired && !seedPath
              ? "Choose the seed file first."
              : null;

  async function runAddCheck(id: string, name: string) {
    if (!onCheckAddPerson) {
      return;
    }
    setChecking(true);
    setAddError(null);
    try {
      setAddCheck(await onCheckAddPerson(id, name));
    } catch (error) {
      setAddCheck(null);
      setAddError(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The plan check did not finish. Try again.",
      );
    } finally {
      setChecking(false);
    }
  }

  // The design matrix can preselect a person by id. Resolve the account
  // without a search, so the capture opens on the check state.
  useEffect(() => {
    const id = new URLSearchParams(window.location.search).get("person");
    if (!addOpen || !id || picked) {
      return;
    }
    void resolveBotMember(id)
      .then((result) => {
        setPicked(result.person);
        void runAddCheck(result.person.id, result.person.name);
      })
      .catch(() => {
        // The host can still search or paste.
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [addOpen]);

  const addStage = data.event?.stage;
  const addSeedPhase =
    addStage === "Setup" ||
    addStage === "Join phase" ||
    (addStage === "Schedule review" && data.event?.mode === "Queue");
  useEffect(() => {
    if (addOpen && !addSeedPhase) {
      setSeedPath(null);
    }
  }, [addOpen, addSeedPhase]);

  async function chooseSeed() {
    const path = await pickFile();
    if (path) {
      setSeedPath(path);
    }
  }

  // One close path for the X, Escape, Cancel, and a finished add, so a stale
  // person or plan check never returns with the dialog.
  function closeAddPerson() {
    setAddOpen(false);
    setPicked(null);
    setAddCheck(null);
    setSeedPath(null);
    setAddError(null);
  }

  // MSW-246: one nudge, then the row says when the next one is allowed.
  async function nudgeOne(row: PersonRow) {
    if (!onNudge || !row.nudge.allowed) {
      return;
    }
    setFileError(null);
    try {
      const result = await onNudge(row.id);
      if (result.sent) {
        setRows((current) =>
          current.map((person) =>
            person.id === row.id
              ? {
                  ...person,
                  nudge: {
                    allowed: false,
                    reason: "You nudged this turn recently. One nudge for each turn.",
                    lastAt: result.lastAt,
                  },
                }
              : person,
          ),
        );
      } else {
        setFileError({
          id: row.id,
          text: result.reason ?? "The nudge was not sent.",
        });
      }
    } catch (error) {
      setFileError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The nudge was not sent.",
      });
    }
  }

  async function nudgeAll() {
    if (!onNudgeNeeding || nudgeCount === 0) {
      return;
    }
    try {
      const sent = await onNudgeNeeding();
      if (sent > 0) {
        setRows((current) =>
          current.map((person) =>
            person.nudge.allowed
              ? {
                  ...person,
                  nudge: {
                    allowed: false,
                    reason: "You nudged this turn recently. One nudge for each turn.",
                    lastAt: nowSecs(),
                  },
                }
              : person,
          ),
        );
      }
    } catch (error) {
      setFileError({
        id: "all",
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The nudges were not sent.",
      });
    }
  }

  useEffect(() => {
    setRows(data.rows);
  }, [data]);

  useEffect(() => {
    if (!menuFor) {
      return;
    }
    function close(event: PointerEvent) {
      const target = event.target as HTMLElement | null;
      // The panel renders in a portal on document.body, so it is outside the
      // .row-menu anchor. Keep the menu open when the press is on the panel,
      // or the item unmounts before its click runs.
      if (!target?.closest(".row-menu, .row-menu__panel")) {
        setMenuFor(null);
      }
    }
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [menuFor]);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return rows.filter((row) => {
      const matchesQuery =
        needle.length === 0 ||
        [row.displayName, row.id, row.deliveryRisk ? "delivery risk" : ""]
          .join(" ")
          .toLowerCase()
          .includes(needle);
      const matchesRole = role === "all" || row.role === role;
      const matchesShownStatus = matchesStatus(row, status);
      const matchesRisk = !riskOnly || row.deliveryRisk;
      return matchesQuery && matchesRole && matchesShownStatus && matchesRisk;
    });
  }, [query, riskOnly, role, rows, status]);

  // Every number comes from the same derived status the row shows.
  const counts = data.counts ?? statusCounts(rows);
  // R1 #11: a cap that every row shares shows once in the totals line, not
  // as a column of the same number.
  const caps = new Set(rows.map((row) => shownClaimCap(row, data.event)));
  const sharedCap = rows.length > 1 && caps.size === 1 ? [...caps][0]! : null;
  const totals = counts;
  const fillIns = counts.fillIns;
  const risk = rows.filter((row) => row.deliveryRisk).length;
  const awayStartAt = zonedEpoch(awayStart, timezone);
  const awayEndAt = zonedEpoch(awayEnd, timezone);
  const awayValid =
    Number.isFinite(awayStartAt) && Number.isFinite(awayEndAt) && awayStartAt < awayEndAt;

  // One stable toggle for every row. A new function on each 30 s refresh made
  // the open menu run its focus setup again and jump back to item one.
  const toggleMenu = useCallback((id: string) => {
    setMenuFor((current) => (current === id ? null : id));
  }, []);

  function openAway(row: PersonRow) {
    if (!awayOffered(data.event)) {
      return;
    }
    setMenuFor(null);
    setAwayFor(row);
    setAwayStart(formatZonedField(nowSecs() + 86_400, timezone));
    setAwayEnd(formatZonedField(nowSecs() + 2 * 86_400, timezone));
    setAwayNote("");
  }

  function openClaim(row: PersonRow) {
    setMenuFor(null);
    setClaimFor(row);
    setClaimValue(String(shownClaimCap(row, data.event)));
    setClaimError(null);
  }

  function openPersonAction(kind: "remove" | "link", row: PersonRow) {
    setMenuFor(null);
    setPersonError(null);
    setRemoveReason("");
    setLinkTarget("");
    setPersonDialog({ kind, row });
  }

  async function claimOfferFor(row: PersonRow) {
    setMenuFor(null);
    setPersonBusy(true);
    setRowError(null);
    try {
      const next = await claimForParticipant(row.id);
      setRows(next.rows);
      onRosterChanged?.(next);
    } catch (error) {
      setRowError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The offer was not claimed. Try again.",
      });
    } finally {
      setPersonBusy(false);
    }
  }

  async function addSeedFor(row: PersonRow) {
    setMenuFor(null);
    setPersonBusy(true);
    setRowError(null);
    try {
      const path = await pickFile();
      if (!path) {
        return;
      }
      const next = await addSeedForParticipant(row.id, path);
      setRows(next.rows);
      onRosterChanged?.(next);
    } catch (error) {
      setRowError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The seed was not added. Try again.",
      });
    } finally {
      setPersonBusy(false);
    }
  }

  async function extendFor(row: PersonRow) {
    setMenuFor(null);
    setPersonBusy(true);
    setRowError(null);
    try {
      const next = await extendForParticipant(row.id, 6);
      setRows(next.rows);
      onRosterChanged?.(next);
    } catch (error) {
      setRowError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The extension was not requested. Try again.",
      });
    } finally {
      setPersonBusy(false);
    }
  }

  async function skipForParticipantNow(row: PersonRow) {
    setPersonBusy(true);
    setRowError(null);
    try {
      const next = await skipForParticipant(row.id);
      setRows(next.rows);
      setSkipTarget(null);
      onRosterChanged?.(next);
    } catch (error) {
      setRowError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The turn was not skipped. Try again.",
      });
    } finally {
      setPersonBusy(false);
    }
  }

  async function cancelRestoreAsk(row: PersonRow) {
    setMenuFor(null);
    setPersonBusy(true);
    setRowError(null);
    try {
      const next = await cancelRestoreInvite(row.id);
      setRows(next.rows);
      onRosterChanged?.(next);
    } catch (error) {
      setRowError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The restore ask was not cancelled. Try again.",
      });
    } finally {
      setPersonBusy(false);
    }
  }

  async function confirmLeave() {
    if (!leaveFor || leaveBusy) {
      return;
    }
    const target = leaveFor;
    setLeaveBusy(true);
    setLeaveError(null);
    try {
      await onLeaveChange?.(target.row.id, target.leave);
      const holding = target.row.holding ?? target.row.offer;
      const carry =
        target.leave && holding && data.event?.mode !== "Queue" && data.event?.stage !== "Paused"
          ? holding
          : null;
      setLeaveFor(null);
      if (carry) {
        onCarryFillIn?.({
          trackCode: carry.trackCode,
          roundNo: carry.roundNo,
          holderName: target.row.displayName,
          holderState: "left the event",
          deadlineAt:
            data.event?.round === carry.roundNo ? (data.event.roundDeadlineAt ?? null) : null,
        });
      }
    } catch (error) {
      setLeaveError(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The change was not saved. Try again.",
      );
    } finally {
      setLeaveBusy(false);
    }
  }

  async function restoreRemoved(row: PersonRow) {
    if (!onRestoreRemoved || personBusy) {
      return;
    }
    setPersonBusy(true);
    setPersonError(null);
    try {
      await onRestoreRemoved(row.id);
      setRestoreRemovedFor(null);
    } catch (error) {
      setPersonError(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The person was not restored. Try again.",
      );
    } finally {
      setPersonBusy(false);
    }
  }

  async function runPersonAction() {
    if (!personDialog || personBusy) {
      return;
    }
    setPersonBusy(true);
    setPersonError(null);
    try {
      const next =
        personDialog.kind === "remove"
          ? await removeParticipant(personDialog.row.id, removeReason)
          : await linkAccounts(personDialog.row.id, linkTarget);
      setRows(next.rows);
      onRosterChanged?.(next);
      setPersonDialog(null);
    } catch (error) {
      setPersonError(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : personDialog.kind === "remove"
              ? "The person was not removed. Try again."
              : "The accounts were not linked. Try again.",
      );
    } finally {
      setPersonBusy(false);
    }
  }

  async function runUnlink(row: PersonRow) {
    setMenuFor(null);
    setPersonError(null);
    try {
      const next = await unlinkAccounts(row.id);
      setRows(next.rows);
      onRosterChanged?.(next);
    } catch (error) {
      setFileError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The accounts were not unlinked. Try again.",
      });
    }
  }

  function togglePause(row: PersonRow) {
    setMenuFor(null);
    setRows((current) =>
      current.map((person) =>
        person.id === row.id
          ? {
              ...person,
              status: person.status === "Paused" ? "Ready" : "Paused",
            }
          : person,
      ),
    );
    onSetPaused(row.id, row.status !== "Paused");
  }

  const strictAway = data.event?.handoffPolicy === "Strict";
  const [copyNote, setCopyNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [fileError, setFileError] = useState<{
    id: string;
    text: string;
  } | null>(null);

  // D-077: the person and the turn are known, so the host picks only the
  // file. A person with no held turn gets the reason in the menu.
  async function addFile(row: PersonRow) {
    if (!onAddFile) {
      return;
    }
    setFileError(null);
    try {
      const path = await pickFile();
      if (!path) {
        return;
      }
      await onAddFile(row.id, path);
    } catch (error) {
      setFileError({
        id: row.id,
        text:
          typeof error === "string"
            ? error
            : error instanceof Error
              ? error.message
              : "The file was not added. Choose it again.",
      });
    }
  }

  if (!data.event) {
    return (
      <div className="view">
        <PageHeader
          title="Participants"
          description="Each participant owns one anonymous track. Fill-ins join without a personal track."
        />
        <NoEventState onOpenSetup={() => onAction("Open event setup")} />
      </div>
    );
  }

  // An offer is a held turn for leave and remove: the engine skips it too.
  const leaveTurn = leaveFor ? (leaveFor.row.holding ?? leaveFor.row.offer) : null;
  // A paused event refuses a fill-in, so the leave does not carry one.
  const carryTurn =
    leaveTurn !== null && data.event?.mode !== "Queue" && data.event?.stage !== "Paused";
  const removeTurn = personDialog ? (personDialog.row.holding ?? personDialog.row.offer) : null;
  return (
    <div className="view">
      <PageHeader
        title="Participants"
        description={
          hideNames
            ? "Seed owner names are hidden in track lines. Participant names stay visible on this page, so do not share it."
            : data.event.openSchedule
              ? data.event.mode === "Queue"
                ? "Open schedule is on. Participants see who edited what so far."
                : "Open schedule is on. Participants see who edits which track in each round."
              : messages.privacy
        }
        actions={
          <>
            <Button
              variant="secondary"
              icon="plus"
              onClick={() => setAddOpen(true)}
              disabled={addRefusal !== null}
              describedBy={addRefusal ? "add-person-refusal" : undefined}
            >
              Add a person
            </Button>
            <Button
              variant="secondary"
              icon="mail"
              onClick={() => void nudgeAll()}
              disabled={nudgeCount === 0}
              describedBy={nudgeCount === 0 ? "nudge-all-refusal" : undefined}
            >
              {nudgeCount === 0
                ? "Nudge people"
                : `Nudge ${nudgeCount} ${nudgeCount === 1 ? "person" : "people"}`}
            </Button>
            <Button
              variant="secondary"
              icon="download"
              readOnlyAllowed
              onClick={() => exportPeopleCsv(rows, timezone, capLimit)}
              disabled={rows.length === 0}
            >
              Export CSV
            </Button>
            {onRefresh ? (
              <Button variant="secondary" icon="refresh" readOnlyAllowed onClick={onRefresh}>
                Refresh
              </Button>
            ) : null}
          </>
        }
      />

      {addRefusal ? (
        <p className="field-help" id="add-person-refusal">
          {addRefusal}
        </p>
      ) : null}
      {nudgeCount === 0 ? (
        <p className="field-help" id="nudge-all-refusal">
          Everyone editing a turn is done, or was nudged in the last 6 hours.
        </p>
      ) : null}
      {fileError?.id === "all" ? (
        <p className="field-help field-help--danger" role="alert">
          {fileError.text}
        </p>
      ) : null}
      <p className="field-help">
        Holding shows whose seed it is, {data.event?.mode === "Queue" ? "the step" : "the round"},
        and the due time. The eye in the top bar hides names for screen sharing.
      </p>
      {data.event.openSchedule ? (
        <div className="banner banner--warn" role="status">
          <Icon name="eye-off" size={20} />
          <div>
            {data.event.mode === "Queue" ? (
              <>
                <strong>Open schedule is on.</strong> Participants see the live history of who
                edited what so far. They do not see seed owners, titles, or comments.
              </>
            ) : (
              <>
                <strong>Open schedule is on.</strong> Participants see who edits which track in each
                round. They do not see seed owners, titles, or comments.
              </>
            )}
          </div>
        </div>
      ) : null}

      <p className="field-help" aria-label="Participant totals">
        {[
          `${totals.active} active`,
          sharedCap !== null ? capWords(data.event?.mode).total(sharedCap) : null,
          totals.late > 0 ? `${totals.late} late` : null,
          totals.editing > 0 ? `${totals.editing} editing` : null,
          totals.paused > 0 ? `${totals.paused} paused` : null,
          totals.fillIns > 0
            ? `${totals.fillIns} ${totals.fillIns === 1 ? "fill-in" : "fill-ins"}`
            : null,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {/* The labels are one word each; the meaning waits behind one line, so
          the table starts higher (visual review, cycle 5). */}
      <details className="status-legend-disclosure">
        <summary>What the labels mean</summary>
        <p className="field-help status-legend" role="note" aria-label="Status legend">
          {STATUS_FILTERS.map((value) => (
            <span key={value}>
              <strong>{value}</strong>: {legend[value]}{" "}
            </span>
          ))}
        </p>
      </details>
      {counts.gone > 0 ? (
        <p className="field-help">
          {counts.gone} {counts.gone === 1 ? "person is" : "people are"} left or removed. They stay
          in the table.{" "}
          {restoreRefusalNow
            ? "The event is revealed, so nobody can return."
            : "A person who left can be asked back, and a removed person can be restored."}
        </p>
      ) : null}

      {risk > 0 ? (
        <p className="banner banner--warn" role="status">
          <Icon name="alert" size={16} />
          {risk} {risk === 1 ? "participant did not get" : "participants did not get"} a direct
          message from the bot. Review “Private thread if a direct message fails” in Settings.
          <button
            type="button"
            data-read-only-allowed="true"
            className="link-button"
            aria-pressed={riskOnly}
            onClick={() => {
              if (riskOnly) {
                setRiskOnly(false);
                return;
              }
              setRiskOnly(true);
              setQuery("");
              setRole("all");
              setStatus("all");
            }}
          >
            {riskOnly ? "Show everyone" : "Show these people"}
          </button>
          <button
            type="button"
            data-read-only-allowed="true"
            className="link-button"
            onClick={() => onAction("Open settings")}
          >
            Open settings
          </button>
        </p>
      ) : null}

      <p className="visually-hidden" role="status" aria-live="polite">
        {copyNote?.ok ? copyNote.text : ""}
      </p>
      {copyNote && !copyNote.ok ? (
        <p className="field-help field-help--danger" role="alert">
          {copyNote.text}
        </p>
      ) : null}

      <section className="filter-bar" aria-label="Participant filters">
        <div className="search">
          <Icon name="search" size={18} />
          <label className="visually-hidden" htmlFor="people-search">
            Search participants
          </label>
          <input
            id="people-search"
            data-read-only-allowed="true"
            className="input input--search"
            placeholder="Search a person"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
        {fillIns > 0 ? (
          <div className="select-wrap">
            <label className="visually-hidden" htmlFor="people-role">
              Filter by role
            </label>
            <select
              id="people-role"
              data-read-only-allowed="true"
              className="input"
              value={role}
              onChange={(event) => setRole(event.target.value)}
            >
              <option value="all">All roles</option>
              <option value="Participant">Participants</option>
              <option value="Fill-in">Fill-ins</option>
            </select>
          </div>
        ) : null}
        <div className="select-wrap">
          <label className="visually-hidden" htmlFor="people-status">
            Filter by status
          </label>
          <select
            id="people-status"
            data-read-only-allowed="true"
            className="input"
            value={status}
            onChange={(event) => setStatus(event.target.value)}
          >
            <option value="all">All statuses</option>
            {STATUS_FILTERS.map((value) => (
              <option value={value} key={value}>
                {value}
              </option>
            ))}
          </select>
        </div>
        <p className="filter-count" role="status">
          {filtered.length} of {rows.length}
        </p>
      </section>

      {filtered.length === 0 ? (
        <EmptyState
          icon="users"
          title={
            rows.length === 0 ? "Nobody has seeded a track yet" : "No people match this filter"
          }
          detail={
            rows.length === 0
              ? data.event && joinCard(data.event).open
                ? `Joining is open. Share the join instructions. A person without a first track leaves the event when you ${closeVerb(data.event)} and gets one message.`
                : data.event?.lateSeedCount
                  ? "Join intake is closed. Open mission control to decide a late seed."
                  : "Join intake is closed. Nobody can join now."
              : "Clear the search or choose another role or status."
          }
          action={
            rows.length > 0 ? (
              <Button
                variant="primary"
                onClick={() => {
                  setQuery("");
                  setRole("all");
                  setStatus("all");
                  setRiskOnly(false);
                }}
              >
                Clear filters
              </Button>
            ) : (
              <Button variant="secondary" onClick={() => onAction("Open Mission control")}>
                Open Mission control
              </Button>
            )
          }
        />
      ) : (
        <div
          className={`table-card people-table-card ${
            filtered.length > 16 ? "table-card--bounded" : ""
          }`}
          tabIndex={filtered.length > 16 ? 0 : undefined}
          aria-label={filtered.length > 16 ? "Participant table, scroll for more rows" : undefined}
        >
          <table className="people-table">
            <caption className="visually-hidden">
              Participants, status, seed track, tracks, join date, and actions
            </caption>
            <thead>
              <tr>
                <th scope="col">Person</th>
                <th scope="col">Status</th>
                <th scope="col">Holding</th>
                <th scope="col">Seed track</th>
                {sharedCap === null ? (
                  <th scope="col" className="col-tracks">
                    {capWords(data.event?.mode).column}
                  </th>
                ) : null}
                <th scope="col" className="col-joined">
                  Joined
                </th>
                <th scope="col" className="col-action">
                  <span className="visually-hidden">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {filtered.map((row) => (
                <tr key={row.id}>
                  <td>
                    <span className="cell-label">Person</span>
                    <span className="person-cell">
                      <span>
                        <span className="person-name">
                          <strong>{row.displayName}</strong>
                          {row.role === "Fill-in" ? (
                            <span className="role role--fill">Fill-in</span>
                          ) : null}
                          {row.deliveryRisk ? (
                            <span
                              className="risk-mark"
                              title="The bot could not send a direct message."
                            >
                              <Icon name="alert" size={13} />
                              <span className="visually-hidden">Message failure</span>
                            </span>
                          ) : null}
                        </span>
                        {row.away.length > 0 ? (
                          <small className="person-meta person-away">
                            <Icon name="calendar" size={13} /> Away{" "}
                            {formatAwayShort(row.away[0].startsAt, row.away[0].endsAt, timezone)}
                            {row.away.length > 1 ? ` +${row.away.length - 1}` : ""}
                          </small>
                        ) : null}
                        {row.linkedName ? (
                          <small className="person-meta person-linked">
                            <Icon name="users" size={13} /> Linked to {row.linkedName} (same person)
                          </small>
                        ) : null}
                      </span>
                    </span>
                  </td>
                  <td>
                    <span className="cell-label">Status</span>
                    <StatusChip plain tone={chipTone(shownStatus(row))}>
                      {shownStatus(row)}
                    </StatusChip>
                    {row.offer ? (
                      <small className="person-expiry">
                        <StatusChip plain tone="info">
                          Offer out
                        </StatusChip>
                      </small>
                    ) : null}
                    {row.stepIn ? (
                      <small className="person-expiry">
                        <StatusChip plain tone="ok" icon="users">
                          Will step in
                        </StatusChip>
                      </small>
                    ) : null}
                    {row.blocked ? (
                      <small className="person-expiry">
                        <StatusChip plain tone="danger" icon="lock">
                          Blocked
                        </StatusChip>
                      </small>
                    ) : null}
                    {row.restorePending ? (
                      <small className="muted person-expiry">
                        {restoreRefusalNow
                          ? "Restore ask closed"
                          : `Restore asked${
                              row.restoreExpiresAt
                                ? ` · expires ${formatInstant(row.restoreExpiresAt, timezone)}`
                                : ""
                            }`}
                      </small>
                    ) : null}
                  </td>
                  <td>
                    <span className="cell-label">Holding</span>
                    {row.offer ? (
                      <div>
                        <span>
                          {track.name(row.offer.trackCode)} ·{" "}
                          {data.event?.mode === "Queue"
                            ? `Step ${Math.max(1, row.offer.roundNo - 1)}`
                            : `Round ${row.offer.roundNo}`}
                        </span>
                        <div className="field-help">
                          {paused
                            ? "Claim window on hold until you resume"
                            : row.offer.dueAt
                              ? `Claim by ${formatInstant(row.offer.dueAt, timezone)} (event time)`
                              : "Claim window open"}
                        </div>
                      </div>
                    ) : row.holding ? (
                      <div>
                        <span>
                          {track.name(row.holding.trackCode)} ·{" "}
                          {data.event?.mode === "Queue"
                            ? `Step ${Math.max(1, row.holding.roundNo - 1)}`
                            : `Round ${row.holding.roundNo}`}
                        </span>
                        <div className="field-help">
                          {paused
                            ? "Due time on hold until you resume"
                            : row.holding.dueAt
                              ? `Due ${formatInstant(row.holding.dueAt, timezone)} (event time)`
                              : "No due time"}
                        </div>
                        <Button
                          variant="quiet"
                          icon="mail"
                          onClick={() => void nudgeOne(row)}
                          disabled={!row.nudge.allowed}
                          describedBy={row.nudge.allowed ? undefined : `nudge-reason-${row.id}`}
                        >
                          Nudge
                        </Button>
                        {!row.nudge.allowed ? (
                          <div className="field-help" id={`nudge-reason-${row.id}`}>
                            {row.nudge.reason}
                          </div>
                        ) : null}
                      </div>
                    ) : row.submitted ? (
                      <div>
                        <span>
                          {track.name(row.submitted.trackCode)} ·{" "}
                          {data.event?.mode === "Queue"
                            ? `Step ${Math.max(1, row.submitted.roundNo - 1)}`
                            : `Round ${row.submitted.roundNo}`}
                        </span>{" "}
                        {row.submitted.late ? (
                          <StatusChip plain tone="warn">
                            late
                          </StatusChip>
                        ) : null}
                        <div className="field-help">
                          {row.status === "Removed" || row.status === "Left" || row.blocked
                            ? "Their last file stays until the track moves."
                            : "Submitted. You can replace the file until the track moves."}
                        </div>
                      </div>
                    ) : (
                      <span className="muted">No turn now</span>
                    )}
                  </td>
                  <td>
                    <span className="cell-label">Seed track</span>
                    {row.seedTrack ? "Sent" : <span className="muted">No personal track</span>}
                  </td>
                  {sharedCap === null ? (
                    <td className="col-tracks">
                      <span className="cell-label">{capWords(data.event?.mode).column}</span>
                      <span className="handoff-count">
                        {claimCapColumnValue(shownClaimCap(row, data.event))}
                      </span>
                    </td>
                  ) : null}
                  <td className="col-joined">
                    <span className="cell-label">Joined</span>
                    <time>{formatDate(row.joinedAt, timezone)}</time>
                  </td>
                  <td className="col-action">
                    <RowActions
                      row={row}
                      timezone={timezone}
                      open={menuFor === row.id}
                      onToggle={toggleMenu}
                      onAway={() => openAway(row)}
                      onClaimCap={() => openClaim(row)}
                      canSetClaimCap={canChangeClaimCap}
                      capAction={capWords(data.event?.mode).action}
                      awayState={awayState}
                      onPause={() => togglePause(row)}
                      onLeave={() => {
                        setLeaveError(null);
                        setLeaveFor({ row, leave: true, step: 1 });
                      }}
                      onRestore={() => {
                        setLeaveError(null);
                        setLeaveFor({ row, leave: false, step: 1 });
                      }}
                      onRestoreRemoved={
                        canRestoreRemoved ? () => setRestoreRemovedFor(row) : undefined
                      }
                      restoreRefusal={restoreRefusalNow}
                      onCancelRestore={() => void cancelRestoreAsk(row)}
                      trackLabel={track.name}
                      onAddSeed={
                        row.seedTrack === null &&
                        (data.event?.stage === "Setup" ||
                          data.event?.stage === "Join phase" ||
                          (data.event?.stage === "Paused" && data.event.seedRoundOpen) ||
                          (data.event?.stage === "Schedule review" && data.event.mode === "Queue"))
                          ? () => void addSeedFor(row)
                          : undefined
                      }
                      onClaimFor={() => void claimOfferFor(row)}
                      onExtendFor={() => void extendFor(row)}
                      onSkipFor={() => {
                        setMenuFor(null);
                        setSkipTarget(row);
                      }}
                      onRemove={() => openPersonAction("remove", row)}
                      onBan={() => {
                        setMenuFor(null);
                        setBanFor(row);
                      }}
                      onLink={() => openPersonAction("link", row)}
                      onUnlink={() => {
                        setMenuFor(null);
                        setUnlinkFor(row);
                      }}
                      onCopied={setCopyNote}
                      onAddFile={() => void addFile(row)}
                      onCompare={() => {
                        setMenuFor(null);
                        setCompareFor(row);
                      }}
                      onOpenSettings={onOpenSettings}
                    />
                    {fileError?.id === row.id ? (
                      <small className="row-error" role="alert">
                        {fileError.text}
                      </small>
                    ) : null}
                    {rowError?.id === row.id ? (
                      <small className="row-error" role="alert">
                        {rowError.text}
                      </small>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {filtered.length > 16 ? (
        <p className="table-scroll-cue" aria-hidden="true">
          Scroll the table for more rows.
        </p>
      ) : null}

      {compareFor ? (
        <AlbumCompareDialog
          mode={data.event?.mode ?? "Classic"}
          filter={{ holderId: compareFor.id }}
          onClose={() => setCompareFor(null)}
        />
      ) : null}
      {leaveFor && restoreRefusalNow === null ? (
        <Dialog
          title={
            leaveFor.leave
              ? `Mark ${leaveFor.row.displayName} as left`
              : `Restore ${leaveFor.row.displayName}`
          }
          onClose={() => {
            if (!leaveBusy) {
              setLeaveFor(null);
              setLeaveError(null);
            }
          }}
          closeDisabled={leaveBusy}
          busy={leaveBusy}
          footer={
            <>
              <Button
                variant="secondary"
                disabled={leaveBusy}
                onClick={() => {
                  setLeaveFor(null);
                  setLeaveError(null);
                }}
              >
                Cancel
              </Button>
              {leaveFor.step === 1 ? (
                <Button
                  variant={leaveFor.leave ? "danger" : "primary"}
                  className={leaveFor.leave ? "dialog__danger-action" : undefined}
                  disabled={leaveBusy}
                  onClick={() => setLeaveFor({ ...leaveFor, step: 2 })}
                >
                  {leaveFor.leave ? "Mark as left" : "Continue"}
                </Button>
              ) : (
                <Button
                  variant={leaveFor.leave ? "danger" : "primary"}
                  className={leaveFor.leave ? "dialog__danger-action" : undefined}
                  disabled={leaveBusy}
                  aria-busy={leaveBusy}
                  onClick={() => void confirmLeave()}
                >
                  {leaveBusy
                    ? "Saving…"
                    : leaveFor.leave
                      ? carryTurn
                        ? "Mark as left and choose a fill-in"
                        : "Mark as left now"
                      : "Send the restore DM"}
                </Button>
              )}
            </>
          }
        >
          {leaveFor.step === 1 ? (
            leaveFor.leave ? (
              <ul className="dialog-list">
                {/* The exact state before and after. The track and the round
                    matter, so the host sees which empty spot the leave opens. */}
                {leaveTurn ? (
                  <>
                    <li>
                      Before: {leaveFor.row.displayName} is editing{" "}
                      {track.name(leaveTurn.trackCode, leaveTurn.roundNo)}.
                    </li>
                    <li>
                      {data.event?.mode === "Queue"
                        ? queueStopped
                          ? `After: ${track.name(leaveTurn.trackCode)} stays out. The queue is stopped.`
                          : `After: ${track.name(leaveTurn.trackCode)} goes back to the queue unchanged.`
                        : `After: ${track.name(leaveTurn.trackCode)} has no one editing it in ${cycleOf(data.event?.mode, leaveTurn.roundNo)}. ${
                            data.event?.stage === "Paused"
                              ? "Resume the event to choose who takes it."
                              : "You choose who takes the track."
                          }`}
                    </li>
                  </>
                ) : (
                  <li>
                    {leaveFor.row.displayName} is not editing a track now.{" "}
                    {data.event?.mode === "Queue"
                      ? "No turn gets an empty spot from this change."
                      : "No round gets an empty spot from this change."}
                  </li>
                )}
                <li>
                  {capWords(data.event?.mode).column}:{" "}
                  {claimCapColumnValue(shownClaimCap(leaveFor.row, data.event))} planned turns. A
                  fill-in turn does not count.
                </li>
                {leaveFor.row.role === "Participant" ? (
                  <li>This person&apos;s seed track stays in the event and keeps circulating.</li>
                ) : (
                  <li>This person has no personal seed track.</li>
                )}
                <li>Past credits keep the name.</li>
                <li>You can ask them to return; they must accept.</li>
              </ul>
            ) : (
              <p>
                The bot sends one DM with Confirm and Decline.{" "}
                {restoreAskCopy(leaveFor.row, data.event, preLock, queueStopped, queueDone)} The
                invitation expires after 7 days.
              </p>
            )
          ) : (
            <p>
              {leaveFor.leave
                ? leaveTurn
                  ? data.event?.mode === "Queue"
                    ? `Mark ${leaveFor.row.displayName} as left now? ${track.Name(leaveTurn.trackCode)} then has no one editing it in ${cycleOf(data.event?.mode, leaveTurn.roundNo)}. ${queueStopped ? "The queue is stopped, so it stays out." : "The queue offers it again."}`
                    : `Mark ${leaveFor.row.displayName} as left now? ${track.Name(leaveTurn.trackCode)} then has no one editing it in ${cycleOf(data.event?.mode, leaveTurn.roundNo)}. The chooser opens for that track.`
                  : `Mark ${leaveFor.row.displayName} as left now? The audit log records this.`
                : `Send the restore DM to ${leaveFor.row.displayName} now? The audit log records this.`}
            </p>
          )}
          {leaveError ? (
            <p className="field-help field-help--danger" role="alert">
              {leaveError}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {restoreRemovedFor && restoreRefusalNow === null ? (
        <Dialog
          title={`Restore ${restoreRemovedFor.displayName}?`}
          onClose={() => setRestoreRemovedFor(null)}
          footer={
            <>
              <Button
                variant="secondary"
                disabled={personBusy}
                onClick={() => setRestoreRemovedFor(null)}
              >
                Cancel
              </Button>
              <Button
                variant="primary"
                icon="users"
                disabled={personBusy}
                onClick={() => void restoreRemoved(restoreRemovedFor)}
              >
                Restore person
              </Button>
            </>
          }
        >
          <p>
            {restoreRemovedFor.displayName} returns to the event with their role, credits, and seen
            tracks.
            {preLock && restoreRemovedFor.seedTrack === null
              ? " They need a first track to stay in the event."
              : ""}{" "}
            The audit log records this.
          </p>
          {personError ? (
            <p className="field-help field-help--danger" role="alert">
              {personError}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {awayFor && awayOffered(data.event) ? (
        <Dialog
          title={`Away dates for ${awayFor.displayName}`}
          onClose={() => setAwayFor(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setAwayFor(null)}>
                Cancel
              </Button>
              {/* Under full coverage the dates block the schedule: not the
                  default choice. */}
              <Button
                variant={strictAway ? "secondary" : "primary"}
                onClick={() => {
                  if (!awayValid) {
                    setAwayError("The end date must be later than the start date.");
                    document.getElementById("away-start")?.focus();
                    return;
                  }
                  setAwayError(null);
                  onAddAvailability(awayFor.id, awayStartAt, awayEndAt, awayNote.trim());
                  setAwayFor(null);
                }}
              >
                Add away dates
              </Button>
            </>
          }
        >
          {data.event?.mode === "Queue" ? (
            <p>
              This event sends offers in batches, so an away range does not change a plan. Use Pause
              to stop this person&apos;s offers until they are ready again.
            </p>
          ) : strictAway ? (
            <p className="dialog__warning">
              Everyone edits every round in this event, so an away date that overlaps a round stops
              the plan. Set Participation to “Gaps allowed” in Event setup, or move the dates. The
              plan keeps the turns already assigned to this person.
            </p>
          ) : (
            <p>
              The plan keeps the turns already assigned to this person; move one in the schedule if
              the dates overlap. A new plan skips the rounds that overlap the dates.
            </p>
          )}
          {awayFor.away.length > 0 ? (
            <ul className="away-list" role="list">
              {awayFor.away.map((range) => (
                <li key={range.id}>
                  <span>
                    {formatAwayRange(range.startsAt, range.endsAt, timezone)}
                    {range.note ? ` · ${range.note}` : ""}
                  </span>
                  <Button
                    variant="quiet"
                    ariaLabel={`Remove away dates for ${awayFor.displayName}`}
                    onClick={() => onRemoveAvailability(range.id)}
                  >
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          {awayError ? (
            <p className="field-help field-help--danger" id="away-error" role="alert">
              {awayError}
            </p>
          ) : null}
          <Field
            label="Away from"
            htmlFor="away-start"
            helpId="away-start-help"
            help="The event timezone. The dates end at the first time they can work again."
          >
            <ZonedDateTimeInput
              id="away-start"
              zone={timezone}
              describedBy={awayError ? "away-start-help away-error" : "away-start-help"}
              invalid={Boolean(awayError)}
              value={awayStart}
              onChange={setAwayStart}
            />
          </Field>
          <Field
            label="Away until"
            htmlFor="away-end"
            helpId="away-end-help"
            help="The first time they can work again. It must be later than the start date."
          >
            <ZonedDateTimeInput
              id="away-end"
              zone={timezone}
              describedBy={awayError ? "away-end-help away-error" : "away-end-help"}
              invalid={Boolean(awayError)}
              value={awayEnd}
              onChange={setAwayEnd}
            />
          </Field>
          <Field label="Note (host only, shown in the audit log)" htmlFor="away-note">
            <input
              id="away-note"
              className="input"
              value={awayNote}
              onChange={(event) => setAwayNote(event.target.value)}
              placeholder="Travel, work trip"
            />
          </Field>
        </Dialog>
      ) : null}

      {claimFor ? (
        <Dialog
          title={`${capWords(data.event?.mode).column} for ${claimFor.displayName}`}
          onClose={() => setClaimFor(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setClaimFor(null)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                disabled={
                  !Number.isInteger(Number(claimValue)) ||
                  Number(claimValue) < capFloor ||
                  Number(claimValue) > capLimit
                }
                onClick={async () => {
                  const count = Number(claimValue);
                  if (!Number.isInteger(count) || count < capFloor || count > capLimit) {
                    return;
                  }
                  setClaimError(null);
                  try {
                    await onSetClaimCap?.(claimFor.id, count);
                    setRows((current) =>
                      current.map((person) =>
                        person.id === claimFor.id ? { ...person, maxHandoffs: count } : person,
                      ),
                    );
                    setClaimFor(null);
                  } catch (error) {
                    setClaimError(
                      error instanceof Error ? error.message : capWords(data.event?.mode).unchanged,
                    );
                  }
                }}
              >
                {capWords(data.event?.mode).set}
              </Button>
            </>
          }
        >
          <p>
            {claimCapSentence({
              cap: shownClaimCap(claimFor, data.event),
              people: data.event?.participants ?? null,
              tracks: data.event?.tracks ?? null,
            })}{" "}
            An extra turn does not count. Full coverage needs every editing round, and a raise can
            make a strict plan possible.
          </p>
          <Field
            label={capWords(data.event?.mode).column}
            htmlFor="claim-cap"
            helpId="claim-cap-help"
            help={`The number of tracks this person edits. Enter ${capFloor} to ${capLimit}.`}
          >
            <input
              id="claim-cap"
              className="input"
              type="number"
              min={capFloor}
              max={capLimit}
              value={claimValue}
              onChange={(event) => setClaimValue(event.target.value)}
            />
          </Field>
          {claimError ? (
            <p className="field-help field-help--danger" role="alert">
              {claimError}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {personDialog && restoreRefusalNow === null ? (
        <Dialog
          title={
            personDialog.kind === "remove"
              ? `Remove ${personDialog.row.displayName} from the event`
              : `Link another account to ${personDialog.row.displayName}`
          }
          onClose={() => {
            if (!personBusy) {
              setPersonDialog(null);
              setPersonError(null);
            }
          }}
          footer={
            <>
              <Button
                variant="secondary"
                onClick={() => {
                  setPersonDialog(null);
                  setPersonError(null);
                }}
                disabled={personBusy}
              >
                Cancel
              </Button>
              {personDialog.kind === "remove" ? (
                <Button
                  variant="danger"
                  className="dialog__danger-action"
                  onClick={() => void runPersonAction()}
                  disabled={personBusy || removeReason === ""}
                  describedBy={removeReason === "" ? "remove-reason-refusal" : undefined}
                >
                  {personBusy ? "Removing…" : `Remove ${personDialog.row.displayName}`}
                </Button>
              ) : (
                <Button
                  variant="danger"
                  className="dialog__danger-action"
                  onClick={() => void runPersonAction()}
                  disabled={personBusy || linkTarget === ""}
                  describedBy={linkTarget === "" ? "link-account-refusal" : undefined}
                >
                  {personBusy
                    ? "Linking…"
                    : linkTarget
                      ? `Link ${
                          linkCandidates.find((entry) => entry.id === linkTarget)?.displayName ??
                          "accounts"
                        }`
                      : "Link accounts"}
                </Button>
              )}
            </>
          }
        >
          {personDialog.kind === "remove" ? (
            <>
              <ul className="dialog-list">
                <li>
                  {removeTurn
                    ? `Their turn on ${track.name(removeTurn.trackCode, removeTurn.roundNo)} is revoked. ${
                        data.event?.mode === "Queue"
                          ? queueStopped
                            ? "The queue is stopped, so the track stays out."
                            : "The track goes back to the queue."
                          : (data.event?.fillInFlow ?? "host_appoints") === "auto_chain"
                            ? "The track goes on to its next person unchanged."
                            : "The track becomes an empty spot until you choose a fill-in, or pass the track on unchanged."
                      }`
                    : "They hold no turn now, so no track changes."}
                </li>
                <li>
                  {personDialog.row.role === "Fill-in"
                    ? "Their past edits stay in the album."
                    : "Their seed and their past credits stay in the album."}
                </li>
                <li>The bot sends one message. They get no more messages about this event.</li>
                <li>The audit log records the reason. The person does not read it.</li>
                <li>
                  They cannot join again by themselves. You can restore them from Participants.
                </li>
              </ul>
              <Field
                label="Reason"
                htmlFor="remove-reason"
                helpId="remove-reason-help"
                help="Host-only. The person reads a plain message without a reason."
              >
                <select
                  id="remove-reason"
                  className="input"
                  value={removeReason}
                  onChange={(event) => setRemoveReason(event.target.value)}
                >
                  <option value="">Choose a reason</option>
                  <option value="inactive">They did not take part</option>
                  <option value="asked_to_stop">They asked to stop</option>
                  <option value="conduct">Their conduct broke the event rules</option>
                  <option value="other">Another reason</option>
                </select>
              </Field>
              {removeReason === "" ? (
                <p className="field-help" id="remove-reason-refusal">
                  Choose a reason first.
                </p>
              ) : null}
            </>
          ) : (
            <>
              <p>
                The two accounts share seen tracks and own-track exclusions. A track that either
                account has seen, or seeded, is never offered to either one. You can unlink them at
                any time.
              </p>
              <p className="field-help">
                The link never moves a turn, a seed, or a credit. Participants never see it.
              </p>
              <Field
                label="Other account"
                htmlFor="link-account"
                helpId="link-account-help"
                help={
                  linkCandidates.length === 0
                    ? "No other account in this event can be linked."
                    : "Choose the other account of this person. You never type an ID."
                }
              >
                <select
                  id="link-account"
                  className="input"
                  value={linkTarget}
                  disabled={linkCandidates.length === 0}
                  onChange={(event) => setLinkTarget(event.target.value)}
                >
                  <option value="">Choose the other account</option>
                  {linkCandidates.map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.displayName}
                    </option>
                  ))}
                </select>
              </Field>
              {linkTarget === "" ? (
                <p className="field-help" id="link-account-refusal">
                  {linkCandidates.length === 0
                    ? "No other account in this event can be linked."
                    : "Choose the other account first."}
                </p>
              ) : null}
            </>
          )}
          {personError ? (
            <p className="field-help field-help--danger" role="alert">
              {personError}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {banFor ? (
        <BanDialog
          row={banFor}
          eventName={data.event?.name ?? null}
          stage={data.event?.stage}
          fillInFlow={data.event?.fillInFlow ?? "host_appoints"}
          mode={data.event?.mode ?? "Classic"}
          queueStopped={queueStopped}
          onClose={() => setBanFor(null)}
          onBanned={(next) => {
            setRows(next.rows);
            onRosterChanged?.(next);
            setBanFor(null);
          }}
        />
      ) : null}

      {unlinkFor ? (
        <Dialog
          title={`Unlink ${unlinkFor.linkedName ?? "the other account"}?`}
          onClose={() => setUnlinkFor(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setUnlinkFor(null)}>
                Cancel
              </Button>
              <Button
                variant="danger"
                icon="x"
                onClick={async () => {
                  const row = unlinkFor;
                  setUnlinkFor(null);
                  await runUnlink(row);
                }}
              >
                Unlink
              </Button>
            </>
          }
        >
          <p>
            Unlinking splits the seen sets of {unlinkFor.displayName} and {unlinkFor.linkedName}. A
            track one account worked can be offered to the other again.
          </p>
          <p className="field-help">
            The tracks and edits stay. Link the accounts again to share the seen sets.
          </p>
        </Dialog>
      ) : null}

      {skipTarget ? (
        <Dialog
          title={`Skip ${skipTarget.displayName}'s turn${
            skipTarget.holding
              ? ` on ${track.name(skipTarget.holding.trackCode, skipTarget.holding.roundNo)}`
              : ""
          }?`}
          onClose={() => setSkipTarget(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setSkipTarget(null)} disabled={personBusy}>
                Keep the turn
              </Button>
              <Button
                variant="danger"
                onClick={() => void skipForParticipantNow(skipTarget)}
                disabled={personBusy}
              >
                {personBusy ? "Skipping…" : "Skip the turn"}
              </Button>
            </>
          }
        >
          <p>
            {skipTarget.displayName} never gets{" "}
            {skipTarget.holding
              ? track.name(skipTarget.holding.trackCode, skipTarget.holding.roundNo)
              : "this track"}{" "}
            again. The turn is burned, and work they have not sent is lost. This cannot be undone.
          </p>
        </Dialog>
      ) : null}

      {addOpen ? (
        <Dialog
          title="Add a person"
          onClose={closeAddPerson}
          footer={
            <>
              <Button variant="secondary" onClick={closeAddPerson}>
                Cancel
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  if (!picked || !addCheck?.allowed || !onAddPerson) {
                    return;
                  }
                  setAdding(true);
                  setAddError(null);
                  onAddPerson(picked.id, picked.name, seedPath ?? undefined)
                    .then(() => {
                      closeAddPerson();
                    })
                    .catch((error: unknown) => {
                      setAddError(
                        error instanceof Error
                          ? error.message
                          : "The person was not added. Try again.",
                      );
                    })
                    .finally(() => setAdding(false));
                }}
                disabled={confirmRefusal !== null}
                describedBy={
                  confirmRefusal === null
                    ? undefined
                    : addCheck && !addCheck.allowed
                      ? "add-person-check-reason"
                      : "add-person-confirm-help"
                }
              >
                {picked ? `Add ${picked.name}` : "Add person"}
              </Button>
            </>
          }
        >
          <p>
            {addPersonLead(data.event, seedPath !== null)} The app checks the plan and the block
            list before it adds anyone.
          </p>
          <PersonPicker
            id="add-person"
            label="Person"
            value={picked?.id ?? ""}
            selected={picked}
            exclude={excludedPeople}
            onChange={(person) => {
              setPicked(person);
              setSeedPath(null);
              setAddCheck(null);
              setAddError(null);
              if (person) {
                void runAddCheck(person.id, person.name);
              }
            }}
          />
          {data.event?.stage === "Setup" ||
          data.event?.stage === "Join phase" ||
          (data.event?.stage === "Paused" && data.event.seedRoundOpen) ||
          seedRequired ? (
            <Field
              label={seedRequired ? "Seed file (required)" : "Seed file (optional)"}
              htmlFor="add-person-seed"
              helpId="add-person-seed-help"
              help={
                data.event?.stage === "Setup"
                  ? "The app stores the seed now. The event includes it when joining opens."
                  : seedRequired
                    ? "A queue event starts with one active participant for each track."
                    : `Without a seed, the person can still send one until you ${closeVerb(data.event!)}.`
              }
            >
              <div className="header-actions">
                <Button variant="secondary" icon="file" onClick={() => void chooseSeed()}>
                  {seedPath ? "Replace the seed file…" : "Choose a seed file…"}
                </Button>
                <span className="field-help">
                  {seedPath ? seedPath.split(/[\\/]/).pop() : "No seed file chosen."}
                </span>
              </div>
            </Field>
          ) : (
            <p className="field-help">
              A new seed needs {data.event?.mode === "Queue" ? "joining" : "Round 1"} to reopen.
              This add is a fill-in.
            </p>
          )}
          {checking ? (
            <p className="field-help" role="status">
              Checking the plan…
            </p>
          ) : null}
          {addCheck ? (
            <ul className="dialog-list">
              {addCheck.allowed ? (
                <li>
                  <strong>
                    {addCheck.name} starts at {cycleOf(data.event?.mode, addCheck.startRound)}.
                  </strong>
                </li>
              ) : null}
              <li>
                {data.event?.stage === "Schedule review" && data.event.mode === "Queue"
                  ? `${addCheck.name} can take queue offers when the queue starts.`
                  : addCheck.fillIn
                    ? `${addCheck.name} takes fill-in turns, because the plan is set.`
                    : `${addCheck.name} can take any track in the plan.`}
              </li>
              <li>
                {addCheck.name} has seen no tracks, so no track is closed to {addCheck.name}.
              </li>
              <li>History is unchanged. Past credits keep their names.</li>
              {addCheck.allowed && data.event?.stage === "Schedule review" && !addCheck.fillIn ? (
                <li>The draft schedule is set aside. Generate it again before the event starts.</li>
              ) : null}
            </ul>
          ) : null}
          {addCheck && !addCheck.allowed ? (
            <p className="dialog__warning" id="add-person-check-reason" role="alert">
              {addCheck.reason}
            </p>
          ) : null}
          {confirmRefusal !== null && !(addCheck && !addCheck.allowed) ? (
            <p className="field-help" id="add-person-confirm-help">
              {confirmRefusal}
            </p>
          ) : null}
          {addError ? (
            <p className="field-help field-help--danger" role="alert">
              {addError}
            </p>
          ) : null}
        </Dialog>
      ) : null}
    </div>
  );
}

/** What an add means in this phase. */
export function addPersonLead(event: PeopleData["event"], hasSeed = false): string {
  switch (event?.stage) {
    case "Setup": {
      const step = event.mode === "Queue" ? "joining" : "Round 1";
      return hasSeed
        ? `The person is seeded. The bot writes to them when ${step} opens.`
        : `The person is signed up. The bot writes to them when ${step} opens.`;
    }
    case "Join phase":
      return hasSeed
        ? "The person joins now with this seed."
        : "The person joins now. A seed file is optional.";
    case "Schedule review":
      return event.mode === "Queue"
        ? "The person joins the queue. A seed file is required before the queue starts."
        : "The person joins as a fill-in.";
    case "Paused":
      return event.seedRoundOpen
        ? hasSeed
          ? "The person is seeded. Joining is paused: seeds still arrive."
          : "The person is signed up. Joining is paused: seeds still arrive."
        : "The person joins as a fill-in who can take a track that no one else can.";
    case "Active":
      return "The person joins as a fill-in who can take a track that no one else can.";
    default:
      return "The person cannot join now.";
  }
}

/** Why the host cannot add a person in this phase. The button says it too. */
export function addPersonRefusal(event: PeopleData["event"]): string | null {
  if (!event) {
    return "There is no event yet.";
  }
  if (event.stage === "Reveal") {
    return "The event is revealed. Nobody can join now.";
  }
  return null;
}

/** D-127: the engine refuses a restore after the reveal. */
export function restoreRefusal(event: PeopleData["event"]): string | null {
  if (event?.stage === "Reveal") {
    return "The event is revealed. Nobody can return now.";
  }
  return null;
}

/**
 * R10: what a restore DM promises in this state. A pre-lock restore returns
 * through the signup path, and a stopped queue sends no further offers.
 */
function restoreAskCopy(
  row: PersonRow,
  event: PeopleData["event"],
  preLock: boolean,
  queueStopped: boolean,
  queueDone: boolean,
): string {
  const seed =
    row.seedTrack === null ? " A person without a first track needs one to stay in the event." : "";
  if (event?.mode === "Queue") {
    if (preLock) {
      return `Only a confirm returns the person to the queue.${seed} The queue has not started, so no offers come yet. A skipped turn stays skipped.`;
    }
    if (queueDone) {
      return "Only a confirm returns the person to the queue. The queue is done, so no further offers will come. A skipped turn stays skipped.";
    }
    if (queueStopped) {
      return "Only a confirm returns the person to the queue. The queue is stopped. No offers will come again in this event. A skipped turn stays skipped.";
    }
    return "Only a confirm returns the person to the queue. Offers resume at the next batch. A skipped turn stays skipped.";
  }
  if (preLock) {
    return `Only a confirm returns the person.${seed} A skipped turn stays skipped.`;
  }
  return "Only a confirm returns the person, with planned turns from the next round that opens. A skipped turn stays skipped.";
}

function RowActions({
  row,
  timezone,
  open,
  onToggle,
  onAway,
  onClaimCap,
  canSetClaimCap,
  capAction,
  awayState,
  onPause,
  onLeave,
  onRestore,
  onRestoreRemoved,
  onCancelRestore,
  restoreRefusal,
  trackLabel,
  onAddSeed,
  onClaimFor,
  onExtendFor,
  onSkipFor,
  onRemove,
  onBan,
  onLink,
  onUnlink,
  onCopied,
  onAddFile,
  onCompare,
  onOpenSettings,
}: {
  row: PersonRow;
  /** The event time zone, for the restore expiry. */
  timezone?: string;
  open: boolean;
  /** One stable toggle for every row, so a refresh never re-opens focus. */
  onToggle: (id: string) => void;
  onAway: () => void;
  onClaimCap: () => void;
  canSetClaimCap: boolean;
  /** R3 #11: the menu label in the event's mode. */
  capAction: string;
  /** D-125: away dates are offered before the lock, never in queue mode. */
  awayState: "available" | "closed" | "none";
  onPause: () => void;
  onLeave: () => void;
  onRestore: () => void;
  /** D-127: restore an unblocked removed person. */
  onRestoreRemoved?: () => void;
  /** D-127: why the engine refuses a restore now, or null. */
  restoreRefusal?: string | null;
  onCancelRestore: () => void;
  /** D-113: the host label of a track, "Mira's seed" or "a track". */
  trackLabel: (code: string) => string;
  onAddSeed?: () => void;
  onClaimFor: () => void;
  onExtendFor: () => void;
  onSkipFor: () => void;
  onRemove: () => void;
  onBan: () => void;
  onLink: () => void;
  onUnlink: () => void;
  onCopied: (note: { ok: boolean; text: string }) => void;
  onAddFile: () => void;
  /** D-123: play the version before and after each submitted turn. */
  onCompare: () => void;
  /** D-125: the block is lifted in Settings. */
  onOpenSettings?: () => void;
}) {
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const [position, setPosition] = useState({ top: 0, left: 0 });
  /** Only a keyboard close or a chosen item puts focus back on the trigger. */
  const returnFocusRef = useRef(false);

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    returnFocusRef.current = false;
    const trigger = triggerRef.current;
    const panel = panelRef.current;
    if (!trigger || !panel) {
      return;
    }
    // The panel opens below the trigger, never over it. On open, when the
    // panel does not fit below, the content scrolls just enough to make room;
    // the panel opens upward only when the content cannot scroll that far.
    // Layout can still move after the menu opens, so place it again on the
    // next frame and on scroll or resize.
    function place(opening = false) {
      let rect = trigger!.getBoundingClientRect();
      const width = panel!.offsetWidth || 176;
      const height = panel!.offsetHeight || 160;
      const limit = window.innerHeight - 8;
      // Whole pixels plus one gap: a fractional scroll rounds down and would
      // flip the panel upward on the next placement.
      const shortBy = Math.ceil(rect.bottom + 4 + height - limit) + 8;
      const scroller = trigger!.closest<HTMLElement>(".content");
      if (
        opening &&
        shortBy > 8 &&
        scroller &&
        scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop >= shortBy
      ) {
        scroller.scrollTop += shortBy;
        rect = trigger!.getBoundingClientRect();
      }
      const left = Math.min(
        Math.max(8, rect.right - width),
        Math.max(8, window.innerWidth - width - 8),
      );
      const below = rect.bottom + 4;
      const top = below + height > limit ? Math.max(8, rect.top - height - 4) : below;
      setPosition({ top, left });
    }
    place(true);
    const again = () => place();
    const frame = requestAnimationFrame(again);
    void document.fonts?.ready.then(again);
    window.addEventListener("resize", again);
    window.addEventListener("scroll", again, true);
    panel.querySelector<HTMLButtonElement>('[role="menuitem"]:not([disabled])')?.focus({
      preventScroll: true,
    });
    // Menu keys: arrows and Home/End move over the enabled items, Escape and
    // Tab close and return focus to the trigger, and focus leaving the menu
    // closes it. A pointer close leaves focus where the pointer went.
    function menuItems() {
      return [...panel!.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])')];
    }
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault();
        returnFocusRef.current = true;
        onToggle(row.id);
        return;
      }
      const options = menuItems();
      if (options.length === 0) {
        return;
      }
      const index = options.indexOf(document.activeElement as HTMLButtonElement);
      const next =
        event.key === "ArrowDown"
          ? (index + 1) % options.length
          : event.key === "ArrowUp"
            ? (index - 1 + options.length) % options.length
            : event.key === "Home"
              ? 0
              : event.key === "End"
                ? options.length - 1
                : null;
      if (next !== null) {
        event.preventDefault();
        options[next]?.focus();
      }
    }
    function onFocusOut(event: FocusEvent) {
      const to = event.relatedTarget as Node | null;
      if (to && !panel!.contains(to) && to !== trigger) {
        onToggle(row.id);
      }
    }
    document.addEventListener("keydown", onKey);
    panel.addEventListener("focusout", onFocusOut);
    return () => {
      document.removeEventListener("keydown", onKey);
      panel.removeEventListener("focusout", onFocusOut);
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", again);
      window.removeEventListener("scroll", again, true);
      if (returnFocusRef.current && trigger.isConnected) {
        trigger.focus();
      }
    };
  }, [open, onToggle, row.id]);

  if (row.status === "Removed") {
    // D-127: removal is reversible by the host. D-110 still wins: a blocked
    // person must be unblocked in Settings before any restore.
    const blocked = Boolean(row.blocked);
    const refusal = blocked ? "Unblock first in Settings" : (restoreRefusal ?? null);
    return (
      <span className="row-action-note">
        <Button
          variant="quiet"
          icon={blocked ? "lock" : "users"}
          disabled={blocked ? !onOpenSettings : !onRestoreRemoved}
          describedBy={refusal ? `removed-refusal-${row.id}` : undefined}
          onClick={blocked ? onOpenSettings : onRestoreRemoved}
        >
          {blocked ? "Unblock in Settings" : "Restore"}
        </Button>
        {refusal ? (
          <span className="visually-hidden" id={`removed-refusal-${row.id}`}>
            {refusal}
          </span>
        ) : null}
      </span>
    );
  }

  // The host can act for a person who cannot use Discord. The action names
  // the offer or turn, so it never reads as a generic proxy.
  const proxyItems: MenuItem[] = [
    ...(onAddSeed
      ? [
          {
            label: "Add their seed…",
            icon: "file" as const,
            run: onAddSeed,
          },
        ]
      : []),
    ...(row.offer
      ? [
          {
            label: `Claim their offer on ${trackLabel(row.offer.trackCode)}`,
            icon: "check" as const,
            run: onClaimFor,
          },
        ]
      : []),
    ...(row.holding && (row.holding.extensionsUsed ?? 0) < 2
      ? [
          {
            label: "Ask for 6 more hours",
            icon: "clock" as const,
            run: onExtendFor,
          },
        ]
      : []),
    ...(row.holding
      ? [
          {
            label: "Skip their turn…",
            icon: "minus" as const,
            run: onSkipFor,
            danger: true,
          },
        ]
      : []),
  ];
  // The host picks only the file: the person and the turn are known.
  const addFileItem = {
    label: row.submitted && !row.holding ? "Replace their file…" : "Add their file…",
    icon: "file" as const,
    run: onAddFile,
    disabled: !(row.holding || row.submitted),
    hint: row.holding || row.submitted ? null : "No turn to add a file to",
  };
  type MenuItem = {
    label: string;
    icon: Parameters<typeof Icon>[0]["name"];
    run: () => void;
    disabled?: boolean;
    hint?: string | null;
    danger?: boolean;
  };
  const items: MenuItem[] | null =
    row.status === "Left"
      ? row.restorePending
        ? [
            {
              label: "Cancel the restore ask",
              icon: "minus" as const,
              run: onCancelRestore,
              hint: restoreRefusal
                ? "The event is revealed. The ask cannot complete."
                : row.restoreExpiresAt
                  ? `You asked the person to come back. The ask expires ${formatInstant(row.restoreExpiresAt, timezone)}.`
                  : "You asked the person to come back.",
            },
            ...(restoreRefusal
              ? []
              : [{ ...addFileItem, disabled: true, hint: "No turn to add a file to" }]),
            // R12: after the reveal leave and remove are dead. Only Block stays.
            ...(restoreRefusal
              ? []
              : [
                  {
                    label: "Remove from the event…",
                    icon: "trash" as const,
                    run: onRemove,
                    danger: true,
                  },
                ]),
            { label: "Block…", icon: "lock" as const, run: onBan, danger: true },
          ]
        : [
            // D-110: a blocked person cannot come back until the host unblocks
            // them. D-127: the engine refuses every restore after the reveal.
            row.blocked
              ? {
                  label: "Restore",
                  icon: "users" as const,
                  run: onRestore,
                  disabled: true,
                  hint: "Unblock first in Settings",
                }
              : restoreRefusal
                ? {
                    label: "Restore",
                    icon: "users" as const,
                    run: onRestore,
                    disabled: true,
                    hint: restoreRefusal,
                  }
                : { label: "Restore", icon: "users" as const, run: onRestore },
            ...(restoreRefusal
              ? []
              : [{ ...addFileItem, disabled: true, hint: "No turn to add a file to" }]),
            // R12: after the reveal leave and remove are dead. Only Block stays.
            ...(restoreRefusal
              ? []
              : [
                  {
                    label: "Remove from the event…",
                    icon: "trash" as const,
                    run: onRemove,
                    danger: true,
                  },
                ]),
            { label: "Block…", icon: "lock" as const, run: onBan, danger: true },
          ]
      : [
          ...proxyItems,
          // D-125: after the lock, away dates are not offered. The row points
          // to Pause offers, which is the tool a running event has.
          ...(awayState === "available"
            ? [{ label: "Away dates (auto-resume)", icon: "calendar" as const, run: onAway }]
            : awayState === "closed"
              ? [
                  {
                    label: "Away dates (before the lock)",
                    icon: "calendar" as const,
                    run: () => undefined,
                    disabled: true,
                    hint: "Use Pause offers to hold this person's offers now.",
                  },
                ]
              : []),
          ...(canSetClaimCap
            ? [
                {
                  label: capAction,
                  icon: "settings" as const,
                  run: onClaimCap,
                },
              ]
            : []),
          {
            label: row.status === "Paused" ? "Resume offers" : "Pause offers",
            icon: row.status === "Paused" ? ("play" as const) : ("pause" as const),
            run: onPause,
          },
          // R12/R13: after the reveal leave, remove, link, and add file are
          // dead. Only Block stays.
          ...(restoreRefusal
            ? []
            : [{ label: "Mark as left…", icon: "minus" as const, run: onLeave }]),
          ...(restoreRefusal
            ? []
            : [
                row.linkedName
                  ? {
                      label: `Unlink ${row.linkedName}`,
                      icon: "minus" as const,
                      run: onUnlink,
                    }
                  : {
                      label: "Link another account…",
                      icon: "users" as const,
                      run: onLink,
                    },
              ]),
          ...(restoreRefusal ? [] : [addFileItem]),
          { label: "Compare before/after", icon: "play" as const, run: onCompare },
          {
            label: "Copy Discord ID (for support)",
            icon: "copy" as const,
            run: () => {
              const failed = {
                ok: false,
                text: "Could not copy the Discord ID.",
              };
              if (!navigator.clipboard) {
                onCopied(failed);
                return;
              }
              navigator.clipboard.writeText(row.id).then(
                () => onCopied({ ok: true, text: `${row.displayName}'s Discord ID is copied.` }),
                () => onCopied(failed),
              );
            },
          },
          // The two actions that take the person out come last, after a divider.
          // R12: after the reveal only Block stays.
          ...(restoreRefusal
            ? []
            : [
                {
                  label: "Remove from the event…",
                  icon: "trash" as const,
                  run: onRemove,
                  danger: true,
                },
              ]),
          { label: "Block…", icon: "lock" as const, run: onBan, danger: true },
        ];

  if (!items) {
    return <span className="muted">Restore asked</span>;
  }

  return (
    <div className="row-menu">
      <button
        ref={triggerRef}
        id={`row-menu-${row.id}`}
        type="button"
        className="row-menu__trigger"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Actions for ${row.displayName}`}
        onClick={() => onToggle(row.id)}
      >
        <span aria-hidden="true">⋯</span>
      </button>
      {open
        ? createPortal(
            <div
              ref={panelRef}
              className="row-menu__panel"
              role="menu"
              aria-labelledby={`row-menu-${row.id}`}
              style={{ position: "fixed", top: position.top, left: position.left }}
            >
              {items.map((item, index) => (
                <Fragment key={item.label}>
                  {item.danger && !items[index - 1]?.danger ? (
                    <div role="separator" className="row-menu__divider" />
                  ) : null}
                  <button
                    type="button"
                    role="menuitem"
                    className={item.danger ? "row-menu__danger" : undefined}
                    disabled={item.disabled || undefined}
                    title={item.hint ?? undefined}
                    aria-description={item.hint ?? undefined}
                    onClick={() => {
                      returnFocusRef.current = true;
                      onToggle(row.id);
                      item.run();
                    }}
                  >
                    <Icon name={item.icon} size={15} /> {item.label}
                    {item.hint ? <span className="row-menu__hint">{item.hint}</span> : null}
                  </button>
                </Fragment>
              ))}
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

function formatAwayShort(startsAt: number, endsAt: number, timezone?: string) {
  return `${formatDay(startsAt, timezone)}–${formatDay(endsAt, timezone)}`;
}

function formatAwayRange(startsAt: number, endsAt: number, timezone?: string) {
  return `${formatInstant(startsAt, timezone)} to ${formatInstant(endsAt, timezone)}`;
}

export function PeopleSkeleton() {
  return (
    <div className="view" role="status" aria-busy="true" aria-label="Loading participants">
      <span className="visually-hidden">Loading participants</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="110px" height={12} />
          <Skeleton width="420px" height={44} className="skeleton--title" />
          <Skeleton width="min(100%, 560px)" height={16} />
        </div>
      </div>
      <Skeleton width="240px" height={14} />
      <div className="filter-bar">
        <Skeleton width="100%" height={42} />
      </div>
      <div className="table-card">
        <div className="skeleton-table">
          {Array.from({ length: 8 }, (_, index) => (
            <div className="skeleton-row" key={index}>
              <Skeleton width="160px" height={20} />
              <Skeleton width="64px" height={14} />
              <Skeleton width="72px" height={22} />
              <Skeleton width="70px" height={14} />
              <Skeleton width="100px" height={14} />
              <Skeleton width="50px" height={14} />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
