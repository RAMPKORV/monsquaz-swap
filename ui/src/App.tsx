import { capWords } from "./components/claimCap";
import { countOf, plural } from "./i18n";
import { durationOf } from "./contract/actions";
import { botState, gatewayFromBotHealth, type BotState } from "./botState";
import { formatDuration, formatInstant, localZone } from "./format";
import { reportProblem } from "./report";
import { TrackNamesContext, capital, maskNames, trackName, type TrackNames } from "./trackNames";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import packageInfo from "../package.json";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import "./App.scss";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  BrandMark,
  PageHeader,
  Eyebrow,
  NoEventState,
  ReadOnlyContext,
  StatusChip,
  statusIcon,
  type StatusTone,
} from "./components";
import { Icon, type IconName } from "./icons";
import { CommandPalette } from "./CommandPalette";
import { PhaseStepper } from "./PhaseStepper";
import {
  HelpView,
  HELP_PAGES,
  helpPageFromQuery,
  type HelpPageKey,
} from "./components/help/HelpView";
import type {
  AddPersonCheck,
  AuditEntry,
  EventDraft,
  NudgeResult,
  HostProblem,
  HostSettings,
  MissionControl,
  PeopleData,
  PlanData,
  RevealPackage,
  Scenario,
  SetupData,
  SetupReadiness,
  Theme,
  ViewKey,
  Decision,
  WriterStatus,
} from "./types";
import {
  exportAuditCsv,
  HostError,
  describeHostError,
  initialScenario,
  initialView,
  isDemoMode,
  createEvent,
  saveEventSettings,
  decideDeadline,
  decideExpiry,
  decideSeedReview,
  pauseEvent,
  postJoinMessage,
  answerRestore,
  resumeEvent,
  stopQueueEvent,
  extendAfterOutage,
  sendOutageNote,
  decideExtension,
  decideLateSeed,
  dispatchQueueWave,
  extendSeedDeadline,
  uploadPack,
  openSeedRound,
  reopenSeedRound,
  editPlanAssignment,
  generatePlan,
  loadPlanEditCandidates,
  lockRoster,
  moveRoundDeadline,
  openRound,
  revealEvent,
  exportRevealZip,
  exportHandover,
  loadHandover,
  demoHandoverFile,
  repairGroups,
  startQueueEvent,
  startEvent,
  loadAllAuditLog,
  loadAuditLog,
  loadFillInReview,
  loadBackupStatus,
  reloadFromOwner,
  takeOverWriter,
  loadMissionControl,
  loadPeople,
  loadPlan,
  nudgePerson,
  nudgeNeeding,
  checkAddPerson,
  addPerson,
  loadRevealPackage,
  loadSettings,
  loadSetup,
  saveSettings,
  setParticipantPaused,
  setClaimCap,
  addFileForParticipant,
  markParticipantLeft,
  restoreParticipant,
  restoreRemovedParticipant,
  setTrackTitle,
  addAvailability,
  assignFillIn,
  passFillIn,
  startFillInList,
  removeAvailability,
  addTrackComment,
  redactTrackComment,
  sendTestNotification,
} from "./data/client";
import type { PublishResult } from "./PublishDialog";
import { MissionControlSkeleton, MissionControlView } from "./views/MissionControl";
import { deadlineNoun } from "./views/mission/phase";
import { SettingsSkeleton, SettingsView } from "./views/Settings";
import { BotSetupDialog } from "./views/BotSetup";
import { AuditLogSkeleton, AuditLogView } from "./views/AuditLog";
import { SetupSkeleton, SetupView } from "./views/Setup";
import { PeopleSkeleton, PeopleView } from "./views/People";
import type { FillInTarget } from "./FillInLauncher";
import { PlannerSkeleton, PlannerView } from "./views/Planner";
import { QueueView } from "./views/QueueView";
import { RevealSkeleton, RevealView, revealChannelWarning } from "./views/Reveal";

type LoadStatus = "loading" | "ready" | "error";

/** The region a background refresh updates. Only it shows as busy (MSW-261). */
type RefreshKind = "mission" | "plan" | "people" | "setup" | "settings" | "audit" | "reveal";

/** Waits between start-up load attempts: about 7.5 seconds in total. */
const START_RETRY_MS = [250, 500, 1000, 2000, 4000];

const lifecycleItems: Array<{ view: ViewKey; label: string }> = [
  { view: "setup", label: "Setup" },
  { view: "people", label: "Participants" },
  { view: "plan", label: "Schedule" },
  { view: "reveal", label: "Reveal" },
];

const utilityItems: Array<{ view: ViewKey; label: string; icon: IconName }> = [
  { view: "audit", label: "Audit log", icon: "audit" },
  { view: "settings", label: "Settings", icon: "settings" },
];

/** A confirmation is readable five times over; longer would only linger. */
/**
 * MSW-277: a preview build has no file dialog, so it hands the finished bytes
 * to the browser's own download. Nothing here throws for the user.
 */
function downloadText(name: string, text: string, type: string) {
  const link = document.createElement("a");
  link.href = `data:${type};charset=utf-8,${encodeURIComponent(text)}`;
  link.download = name;
  link.rel = "noopener";
  document.body.appendChild(link);
  link.click();
  link.remove();
}

const TOAST_DWELL_MS = 5000;

/**
 * MSW-277: a preview build must not claim a change that it did not make. A
 * host action that the demo store applies reports its real result; every other
 * host action in a preview says this one line and changes nothing.
 */
const PREVIEW_TRUTH = "Preview: this changes nothing here.";

export type ToastTone = "success" | "info" | "warning" | "error";

/**
 * Everything the host must act on stays until dismissed. A confirmation or a
 * preview leaves on its own. The copy is host-written, so the prefix decides.
 */
export function toastTone(text: string): ToastTone {
  if (text.startsWith("Could not") || text.startsWith("Notifications are blocked")) {
    return "error";
  }
  if (
    text.startsWith("Warning:") ||
    text.startsWith("Reveal blocked") ||
    text.startsWith("Resolve ") ||
    text.startsWith("The bot asks ")
  ) {
    return "warning";
  }
  if (text.startsWith("Preview:")) {
    return "info";
  }
  return "success";
}

function isTransientToast(text: string): boolean {
  const tone = toastTone(text);
  return tone === "success" || tone === "info";
}

export default function App() {
  const scenario = useMemo<Scenario>(() => initialScenario(), []);
  const demo = useMemo(() => isDemoMode(), []);
  const staticMode = useMemo(() => new URLSearchParams(window.location.search).has("static"), []);
  const [view, setView] = useState<ViewKey>(() => initialView());
  const [helpPage, setHelpPage] = useState<HelpPageKey>(() => helpPageFromQuery());
  const [status, setStatus] = useState<LoadStatus>("loading");
  const [mission, setMission] = useState<MissionControl | null>(null);
  const [setup, setSetup] = useState<SetupData | null>(null);
  // A refusal or a failure from the last setup save (MSW-202). The demo
  // preview puts the rounds refusal on the field through the draft.
  const [setupProblem, setSetupProblem] = useState<string | null>(null);
  const [people, setPeople] = useState<PeopleData | null>(null);
  const [plan, setPlan] = useState<PlanData | null>(null);
  const [revealPackage, setRevealPackage] = useState<RevealPackage | null>(null);
  const [carriedFillIn, setCarriedFillIn] = useState<FillInTarget | null>(null);
  // R1 #14: Setup's "Upload the starter pack" opens the picker on mission control.
  const [carriedUpload, setCarriedUpload] = useState(false);
  // D-113 / R2 S2: one screen-sharing switch for the whole app. The top bar
  // and the reveal header change the same state, and every view reads it.
  const [hideNames, setHideNamesState] = useState(() => {
    const stored = window.sessionStorage.getItem("msw.hideNames");
    if (stored === "0" || stored === "1") {
      return stored === "1";
    }
    return new URLSearchParams(window.location.search).get("hideNames") === "1";
  });
  // A published reveal shows the published data (names) unless the host hid
  // them for screen sharing. The preview stays hidden by default (MSW-243).
  const hideNamesChosen = useRef(false);
  const setHideNames = useCallback((hidden: boolean) => {
    hideNamesChosen.current = true;
    setHideNamesState(hidden);
  }, []);
  useEffect(() => {
    if (revealPackage?.published && !hideNamesChosen.current) {
      setHideNamesState(false);
    }
  }, [revealPackage?.published]);
  // D-124: leaving the reveal restores the host's pre-reveal choice. Only a
  // change made inside the reveal stays.
  const preRevealHidden = useRef<boolean | null>(null);
  const revealHideChosen = useRef(false);
  // D-124: Hide names masks bare names too, so the mission mask knows every
  // person the snapshot names: holders, late seeds, and seed reviewers.
  const missionPeople = useMemo(() => {
    const found = new Set<string>(mission?.people ?? []);
    for (const decision of mission?.decisions ?? []) {
      if (decision.holderName) found.add(decision.holderName);
    }
    for (const seed of mission?.lateSeeds ?? []) found.add(seed.displayName);
    for (const review of mission?.seedReviews ?? []) found.add(review.displayName);
    for (const hole of mission?.holes ?? []) found.add(hole.displayName);
    for (const entry of mission?.activity ?? []) {
      for (const person of entry.people ?? []) found.add(person);
    }
    return [...found].filter(Boolean);
  }, [mission]);
  const trackNames = useMemo<TrackNames>(
    () => ({
      owners: mission?.trackOwners ?? {},
      people: missionPeople,
      mode: mission?.event?.mode ?? "Classic",
      hidden: hideNames,
      setHidden: setHideNames,
    }),
    [mission?.trackOwners, mission?.event?.mode, missionPeople, hideNames, setHideNames],
  );
  const [settings, setSettings] = useState<HostSettings | null>(null);
  const [originalSettings, setOriginalSettings] = useState<HostSettings | null>(null);
  const [audit, setAudit] = useState<AuditEntry[] | null>(null);
  const [dirty, setDirty] = useState(
    () => isDemoMode() && new URLSearchParams(window.location.search).get("dirty") === "1",
  );
  const [saving, setSaving] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);
  // A refresh keeps the last data on screen and marks only its region busy.
  // `status` stays "ready", so no action blanks the screen (MSW-261).
  const [busyRegion, setBusyRegion] = useState<RefreshKind | null>(null);
  const [auditHasMore, setAuditHasMore] = useState(false);
  const [auditTotal, setAuditTotal] = useState(0);
  const [auditBeforeId, setAuditBeforeId] = useState<number | null>(null);
  const [auditQuery, setAuditQuery] = useState("");
  const auditSearchId = useRef(0);
  const [botLock, setBotLock] = useState<WriterStatus | "unknown" | null>(null);
  // A restore or a takeover stops the bot here until the host reconnects:
  // the pill and the Settings card say so, not only the restore dialog.
  const [botStopped, setBotStopped] = useState(false);
  const [backupRefresh, setBackupRefresh] = useState(0);
  const unknownLock = botLock === "unknown";
  const foreignLock = botLock !== "unknown" && botLock?.state === "foreign";
  // Another computer owns the event, or its copy is ahead of this one
  // (MSW-271). Either way this computer is read-only until it acts.
  const ownerName = botLock !== "unknown" ? (botLock?.ownerName ?? null) : null;
  const newerCopy = botLock !== "unknown" ? (botLock?.newerCopy ?? null) : null;
  const readOnly = foreignLock || Boolean(newerCopy);
  const [takeoverOpen, setTakeoverOpen] = useState(false);
  const [takeoverTyped, setTakeoverTyped] = useState("");
  const [takeoverBusy, setTakeoverBusy] = useState(false);
  const [takeoverProblem, setTakeoverProblem] = useState<HostProblem | null>(null);
  const [reloadBusy, setReloadBusy] = useState(false);
  const createBusy = useRef(false);
  const readOnlyGate = useRef<HTMLFieldSetElement | null>(null);
  // Turn every control that changes the event off, and name the reason on it,
  // so a screen-reader user meets the reason at the control and not only in
  // the banner (MSW-271). A control marked `data-read-only-allowed` only reads or exports,
  // so it stays usable: the host still looks at and exports their own event.
  useEffect(() => {
    const gate = readOnlyGate.current;
    if (!gate || !readOnly) {
      return;
    }
    const reason = "read-only-reason";
    // A summary only opens a disclosure. It never changes the event, so it
    // stays usable: read-only must still read everything.
    const controls = "button, input, select, textarea, [role='button'], [role='switch']";
    const turnOff = (node: Element) => {
      if (!node.matches(controls) || node.closest("[data-read-only-allowed]")) {
        return;
      }
      const element = node as HTMLElement & { disabled?: boolean };
      if ("disabled" in element && !element.disabled) {
        element.disabled = true;
        element.dataset.readOnlyDisabled = "true";
      } else if (!("disabled" in element)) {
        element.setAttribute("aria-disabled", "true");
        element.dataset.readOnlyDisabled = "aria";
      }
      const current = element.getAttribute("aria-describedby") ?? "";
      if (current.split(/\s+/).includes(reason)) {
        return;
      }
      element.dataset.readOnlyDescribedby = current;
      element.setAttribute("aria-describedby", [current, reason].filter(Boolean).join(" "));
    };
    for (const node of gate.querySelectorAll(controls)) {
      turnOff(node);
    }
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        // A view that clears its own disabled state must not re-enable a
        // control while another computer owns the event.
        if (record.type === "attributes" && record.target instanceof Element) {
          turnOff(record.target);
          continue;
        }
        for (const node of record.addedNodes) {
          if (node instanceof Element) {
            turnOff(node);
            for (const child of node.querySelectorAll(controls)) {
              turnOff(child);
            }
          }
        }
      }
    });
    observer.observe(gate, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["disabled"],
    });
    return () => {
      observer.disconnect();
      for (const element of gate.querySelectorAll<HTMLElement>("[data-read-only-disabled]")) {
        if (element.dataset.readOnlyDisabled === "aria") {
          element.removeAttribute("aria-disabled");
        } else if ("disabled" in element) {
          (element as HTMLButtonElement).disabled = false;
        }
        delete element.dataset.readOnlyDisabled;
      }
      for (const element of gate.querySelectorAll<HTMLElement>("[data-read-only-describedby]")) {
        const previous = element.dataset.readOnlyDescribedby ?? "";
        if (previous) {
          element.setAttribute("aria-describedby", previous);
        } else {
          element.removeAttribute("aria-describedby");
        }
        delete element.dataset.readOnlyDescribedby;
      }
    };
  }, [readOnly]);
  const lostLock = botLock !== "unknown" && !foreignLock && Boolean(botLock?.lostLockAt);
  const freeLock = botLock !== "unknown" && !foreignLock && !lostLock && botLock?.state === "free";
  // Without a bot token, "no computer runs the bot" and "could not check"
  // are not news: nothing could run it. Another computer running it still is.
  const botSetUp = settings?.botConfigured ?? true;
  // D-134: the reveal is the one public message that must be easy to find.
  const revealChannelWarningText = revealChannelWarning(settings);
  // Setup Review checks that the bot can reach the server, both channels, and
  // the pack. The pack upload starts a round, after the event exists.
  const setupReadiness: SetupReadiness | null = settings
    ? {
        botConfigured: settings.botConfigured,
        server: settings.guildId ? settings.guildName || "Chosen server" : null,
        announcementChannel: settings.announcementChannelId
          ? settings.announcementChannelName || "Chosen channel"
          : null,
        revealChannel: settings.revealChannelId
          ? settings.revealChannelName || "Chosen channel"
          : null,
        packUploaded: setup?.event?.packId != null,
      }
    : null;
  const channelsReady = Boolean(
    settings?.guildId && settings.announcementChannelId && settings.revealChannelId,
  );
  // An own lock is not a reason: the gateway state says whether the bot runs.
  const botOffReason: "foreign" | "lost" | "free" | "unknown" | null = foreignLock
    ? "foreign"
    : lostLock
      ? "lost"
      : !botSetUp
        ? null
        : freeLock || botStopped
          ? "free"
          : unknownLock
            ? "unknown"
            : null;
  // One bot state for the pill, the Settings chip and bot row, and the
  // Backups card (MSW-207, MSW-228). Every surface renders this value. The
  // mission snapshot is polled, so it is the fact that flips the pill and the
  // card when the bot dies; the settings copy is loaded once.
  const bot = useMemo(
    () =>
      botState({
        configured:
          mission && settings?.botConfigured !== false
            ? mission.bot.status !== "Not configured"
            : (settings?.botConfigured ?? true),
        restored: botStopped,
        writer: mission ? (mission.writer ?? botLock) : botLock,
        gateway: mission ? gatewayFromBotHealth(mission.bot) : settings?.gateway,
      }),
    [settings?.botConfigured, settings?.gateway, mission, botLock, botStopped],
  );
  // One clock for every event screen: the event's own zone wins.
  const eventZone = mission?.event?.hostTimezone ?? settings?.timezone;
  function handleBotStopped() {
    setBotStopped(true);
    setBackupRefresh((count) => count + 1);
  }
  function handleBotLock(writer: WriterStatus | "unknown") {
    setBotLock(writer);
  }
  // Takeover keeps the typed confirmation (MSW-271). The banner switches off
  // when the status reads this computer as the owner.
  async function handleTakeOver() {
    if (takeoverTyped.trim() !== "TAKE OVER" || takeoverBusy) {
      return;
    }
    setTakeoverBusy(true);
    setTakeoverProblem(null);
    try {
      const status = await takeOverWriter(takeoverTyped.trim());
      setBotLock(status.writer);
      setTakeoverOpen(false);
      setTakeoverTyped("");
      setBotStopped(false);
      setToast("This computer now owns the event. Start the bot here.");
      // The status above is the new truth. The demo URL keeps the old
      // scenario, so only a real app re-reads it.
      if (!demo) {
        setBackupRefresh((count) => count + 1);
      }
    } catch (reason) {
      setTakeoverProblem(describeHostError(reason));
    } finally {
      setTakeoverBusy(false);
    }
  }
  // Reload the owner's copy when the folder holds one that reaches it. The
  // current data stays in the recovery folder, so nothing is lost.
  async function handleReloadFromOwner() {
    if (reloadBusy) {
      return;
    }
    setReloadBusy(true);
    try {
      await reloadFromOwner();
      // The reload command returns the restore result, not the lock: read it.
      setBotLock((await loadBackupStatus()).writer);
      setToast(
        "Reloaded from the other computer's copy. This computer stays read-only until it takes over.",
      );
      if (!demo) {
        setBackupRefresh((count) => count + 1);
      }
      reloadView();
    } catch (reason) {
      showError(`Could not reload. ${errorDetail(reason)}`);
    } finally {
      setReloadBusy(false);
    }
  }
  // Every view needs the bot status, not only Settings: Mission control and the
  // status pill say when another computer runs the bot.
  useEffect(() => {
    let live = true;
    loadBackupStatus().then(
      (status) => live && setBotLock(status.writer),
      () => live && setBotLock("unknown"),
    );
    return () => {
      live = false;
    };
  }, [backupRefresh]);
  const reloadFocus = useRef(false);
  const focusMainHeading = () => {
    window.requestAnimationFrame(() => {
      document.querySelector<HTMLElement>("#main h1")?.focus();
    });
  };
  const [errorCode, setErrorCode] = useState("MSW-UI-001");
  const [startDetail, setStartDetail] = useState<string | undefined>();
  const [themeChoice, setThemeChoice] = useState<HostSettings["theme"]>(() => {
    const value = new URLSearchParams(window.location.search).get("theme");
    return value === "light" || value === "dark" ? value : "system";
  });
  const [systemTheme, setSystemTheme] = useState<Theme>("dark");
  // The demo matrix captures the toast state; the app never reads this.
  const [toast, setToastState] = useState<{
    text: string;
    id: number;
    action?: { label: string; onClick: () => void };
  } | null>(() => {
    const notice = isDemoMode() ? new URLSearchParams(window.location.search).get("notice") : null;
    return notice ? { text: notice, id: 0 } : null;
  });
  const [toastHovered, setToastHovered] = useState(false);
  const [toastFocused, setToastFocused] = useState(false);
  const toastId = useRef(0);
  const themeSave = useRef(0);
  const toastDwellLeft = useRef(TOAST_DWELL_MS);
  // A demo notice is a deliberate starting state, not a stale confirmation.
  const toastTouched = useRef(toast !== null);
  const [botDialogOpen, setBotDialogOpen] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "bot",
  );
  const [botDialogIntent, setBotDialogIntent] = useState<"replace" | "map" | null>(() =>
    isDemoMode() && new URLSearchParams(window.location.search).get("botReplace") === "1"
      ? "replace"
      : null,
  );

  function openBotDialog(intent?: "replace" | "map") {
    setBotDialogIntent(intent ?? null);
    setBotDialogOpen(true);
  }
  const [redactionPreview, setRedactionPreview] = useState(false);
  const initialStatusMenuOpen =
    isDemoMode() && new URLSearchParams(window.location.search).get("menu") === "status";
  const [paletteOpen, setPaletteOpen] = useState(
    () => isDemoMode() && new URLSearchParams(window.location.search).get("palette") === "1",
  );

  function setToast(text: string | null, action?: { label: string; onClick: () => void }) {
    toastTouched.current = true;
    setToastHovered(false);
    setToastFocused(false);
    setToastState(text === null ? null : { text, id: ++toastId.current, action });
  }

  // An error is an alert that stays until dismissed; the words carry the tone.
  const showError = (text: string) => setToast(text);

  // A screen change clears a stale confirmation. A toast that the same action
  // just produced, such as a save that closes its dialog, stays.
  useEffect(() => {
    if (toastTouched.current) {
      return;
    }
    setToastState((current) => (current && isTransientToast(current.text) ? null : current));
  }, [view, botDialogOpen, paletteOpen]);

  useEffect(() => {
    toastTouched.current = false;
  });

  // Each message gets the full dwell window. A pause keeps what is left, so
  // leaving the toast does not restart it.
  useEffect(() => {
    toastDwellLeft.current = TOAST_DWELL_MS;
  }, [toast?.id]);

  const toastPaused = toastHovered || toastFocused;
  useEffect(() => {
    if (!toast || !isTransientToast(toast.text) || toastPaused) {
      return;
    }
    const startedAt = Date.now();
    const remaining = toastDwellLeft.current;
    const timer = window.setTimeout(() => {
      setToastState(null);
    }, remaining);
    return () => {
      window.clearTimeout(timer);
      toastDwellLeft.current = Math.max(0, remaining - (Date.now() - startedAt));
    };
  }, [toast, toastPaused]);

  const resolvedTheme: Theme = themeChoice === "system" ? systemTheme : themeChoice;
  const firstView = useRef(true);

  useEffect(() => {
    document.documentElement.dataset.theme = resolvedTheme;
  }, [resolvedTheme]);

  useEffect(() => {
    window.sessionStorage.setItem("msw.hideNames", hideNames ? "1" : "0");
  }, [hideNames]);

  // The reveal always opens stream-safe. An explicit `stream=0` is a review
  // override for the design gate; it is not a participant or host control.
  // D-124: the pre-reveal value returns when the host leaves the reveal.
  useEffect(() => {
    if (view === "reveal") {
      if (preRevealHidden.current === null) {
        preRevealHidden.current = hideNames;
        revealHideChosen.current = false;
        if (new URLSearchParams(window.location.search).get("stream") !== "0") {
          setHideNamesState(true);
        }
      }
      return;
    }
    if (preRevealHidden.current !== null) {
      const previous = preRevealHidden.current;
      preRevealHidden.current = null;
      if (!revealHideChosen.current) {
        setHideNamesState(previous);
      }
      revealHideChosen.current = false;
    }
    // The entry value is captured once; a change inside Reveal is the host's
    // own choice and stays.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view]);

  useEffect(() => {
    const media = window.matchMedia?.("(prefers-color-scheme: light)");
    if (!media) {
      return;
    }
    setSystemTheme(media.matches ? "light" : "dark");
    const listener = (event: MediaQueryListEvent) => {
      setSystemTheme(event.matches ? "light" : "dark");
    };
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }, []);

  useEffect(() => {
    let cancelled = false;
    let retryTimer: number | undefined;
    setStatus("loading");
    const queryTheme = new URLSearchParams(window.location.search).get("theme");
    const load = (attempt: number) =>
      Promise.all([
        loadMissionControl(scenario),
        loadSettings(scenario),
        loadAuditLog(scenario),
        loadSetup(scenario),
        loadPeople(scenario),
        loadPlan(scenario),
        loadRevealPackage(scenario),
      ])
        .then(
          ([nextMission, nextSettings, nextAudit, nextSetup, nextPeople, nextPlan, nextReveal]) => {
            if (cancelled) {
              return;
            }
            if (queryTheme === "light" || queryTheme === "dark") {
              nextSettings = { ...nextSettings, theme: queryTheme };
              setThemeChoice(queryTheme);
            } else {
              setThemeChoice(nextSettings.theme);
            }
            setMission(nextMission);
            setSettings(nextSettings);
            setOriginalSettings(nextSettings);
            setAudit(nextAudit.entries);
            setAuditHasMore(nextAudit.hasMore);
            setAuditTotal(nextAudit.total);
            setAuditBeforeId(nextAudit.nextBeforeId);
            setAuditQuery("");
            auditSearchId.current += 1;
            setSetup(nextSetup);
            setPeople(nextPeople);
            setPlan(nextPlan);
            setRevealPackage(nextReveal);
            setDirty(
              isDemoMode() && new URLSearchParams(window.location.search).get("dirty") === "1",
            );
            setStatus("ready");
          },
        )
        .catch((error: unknown) => {
          if (cancelled) {
            return;
          }
          const problem = describeHostError(error, "MSW-UI-002");
          // A full disk or a locked data folder does not fix itself: show it.
          const dataProblem = problem.code.startsWith("MSW-DATA-");
          // The backend can still be starting (the first launch creates the
          // database). Keep the loading state and retry before an error.
          if (!dataProblem && scenario !== "error" && attempt < START_RETRY_MS.length) {
            retryTimer = window.setTimeout(() => load(attempt + 1), START_RETRY_MS[attempt]);
            return;
          }
          setErrorCode(error instanceof HostError ? error.code : problem.code);
          setStartDetail(dataProblem ? problem.message : undefined);
          setStatus("error");
          if (reloadFocus.current) {
            reloadFocus.current = false;
            focusMainHeading();
          }
        });
    load(0);
    return () => {
      cancelled = true;
      window.clearTimeout(retryTimer);
    };
  }, [reloadToken, scenario]);

  useEffect(() => {
    const titles: Record<ViewKey, string> = {
      mission: "Mission control",
      setup: "Event setup",
      people: "Participants",
      plan: "Schedule planner",
      reveal: "Reveal show",
      settings: "Settings",
      audit: "Audit log",
      help: "Help",
    };
    document.title = `${titles[view]}, Monsquaz Swap`;
    if (firstView.current) {
      firstView.current = false;
      return;
    }
    document.querySelector<HTMLElement>("#main h1")?.focus();
  }, [view]);

  useEffect(() => {
    if (status === "ready" && reloadFocus.current) {
      reloadFocus.current = false;
      focusMainHeading();
    }
  }, [status]);

  useEffect(() => {
    if (view !== "plan") {
      setRedactionPreview(false);
    }
    if (view !== "setup") {
      setSetupProblem(null);
    }
  }, [view]);

  useEffect(() => {
    document.body.classList.toggle("no-scroll", botDialogOpen || paletteOpen);
    return () => document.body.classList.remove("no-scroll");
  }, [botDialogOpen, paletteOpen]);

  // Opening a view reloads its region: a host action on another page must not
  // leave it stale.
  useEffect(() => {
    if (view === "people") {
      void refreshPeople();
    }
    if (view === "plan") {
      void refreshPlan();
    }
    // The view is the trigger; the loaders read the current state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view]);

  // A stage change moves what other views can do, so reload their DTOs. The
  // stage label is the shell's one source; no view keeps its own copy.
  const stage = mission?.event?.stage ?? null;
  const lastStage = useRef<string | null>(null);
  useEffect(() => {
    if (lastStage.current === stage) {
      return;
    }
    if (lastStage.current === null) {
      lastStage.current = stage;
      return;
    }
    lastStage.current = stage;
    if (!stage) {
      return;
    }
    void refreshPeople();
    loadSetup(scenario)
      .then(setSetup)
      .catch(() => undefined);
    // The stage is the trigger; the loaders read the current scenario.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stage, scenario]);

  // The 30 s poll refreshes the mission snapshot on every view, because the
  // top bar reads the bot health from it. A full reload blanked the screen
  // and refetched every command (MSW-261).
  useEffect(() => {
    const timer = window.setInterval(() => {
      void refreshMission({ quiet: true });
      // The writer lock is a live fact too. Without this refresh the read-only
      // gate stayed on after the other computer stopped.
      void loadBackupStatus().then(
        (status) => setBotLock(status.writer),
        () => undefined,
      );
    }, 30_000);
    return () => window.clearInterval(timer);
  }, [scenario]);

  useEffect(() => {
    if (view !== "reveal" || isDemoMode()) {
      return;
    }
    const load = () =>
      loadRevealPackage(scenario)
        .then(setRevealPackage)
        .catch(() => undefined);
    // Opening Reveal loads the package now, so a queue that just finished
    // does not show yesterday's blockers for up to 30 seconds (D-124).
    void load();
    const timer = window.setInterval(() => {
      void load();
    }, 30_000);
    return () => window.clearInterval(timer);
  }, [view, scenario]);

  // Mission control offers the reveal from its own snapshot, which does not
  // refresh the reveal package. Load the package when the reveal becomes the
  // next step, so the shared publish dialog never shows stale turns (MSW-254).
  useEffect(() => {
    if (view !== "mission" || mission?.nextAction?.actionLabel !== "Reveal event") {
      return;
    }
    loadRevealPackage(scenario)
      .then(setRevealPackage)
      .catch(() => undefined);
  }, [view, mission?.nextAction?.actionLabel, scenario]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const modal = document.querySelector('[role="dialog"][aria-modal="true"]');
      if (modal && !modal.classList.contains("palette")) {
        return;
      }
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        if (!readOnly) {
          setPaletteOpen((value) => !value);
        }
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [readOnly]);

  /** Reload every command. Only a new event, a restore, or a retry needs it. */
  function reloadView() {
    reloadFocus.current = true;
    setReloadToken((value) => value + 1);
  }

  /**
   * Update one region in place. The last data stays on screen and only the
   * affected region reports busy, so an action never shows a skeleton.
   */
  async function refreshRegion(
    region: RefreshKind,
    load: () => Promise<void>,
    quiet = false,
  ): Promise<void> {
    if (!quiet) {
      setBusyRegion(region);
    }
    try {
      await load();
    } catch (error) {
      // A failed refresh never replaces what is on screen.
      if (!quiet) {
        showError(`Could not refresh the page. ${errorDetail(error)}`);
      }
    } finally {
      if (!quiet) {
        setBusyRegion((current) => (current === region ? null : current));
      }
    }
  }

  function refreshMission(options?: { quiet?: boolean }) {
    return refreshRegion(
      "mission",
      async () => setMission(await loadMissionControl(scenario)),
      options?.quiet,
    );
  }

  /** D-124/D-126: a stop or a decision changes the reveal gate at once. */
  function refreshReveal() {
    return loadRevealPackage(scenario)
      .then(setRevealPackage)
      .catch(() => undefined);
  }

  function refreshPlan() {
    return refreshRegion("plan", async () => setPlan(await loadPlan(scenario)));
  }

  function refreshPeople() {
    return refreshRegion("people", async () => setPeople(await loadPeople(scenario)));
  }

  function refreshSettings() {
    return refreshRegion("settings", async () => {
      const next = await loadSettings(scenario);
      setSettings(next);
      setOriginalSettings(next);
    });
  }

  async function loadOlderAudit() {
    await refreshRegion("audit", async () => {
      const page = auditQuery.trim()
        ? await loadAuditLog(scenario, auditBeforeId, auditQuery)
        : await loadAuditLog(scenario, auditBeforeId);
      setAudit((current) => [...(current ?? []), ...page.entries]);
      setAuditHasMore(page.hasMore);
      setAuditTotal(page.total);
      setAuditBeforeId(page.nextBeforeId);
    });
  }

  /** The full log is searched on the host, not only the loaded page. */
  async function searchAudit(query: string) {
    const ticket = ++auditSearchId.current;
    setBusyRegion("audit");
    try {
      const page = query.trim()
        ? await loadAuditLog(scenario, null, query)
        : await loadAuditLog(scenario);
      if (ticket !== auditSearchId.current) {
        return;
      }
      setAudit(page.entries);
      setAuditHasMore(page.hasMore);
      setAuditTotal(page.total);
      setAuditBeforeId(page.nextBeforeId);
    } catch (error) {
      if (ticket === auditSearchId.current) {
        showError(`Could not search the audit log. ${errorDetail(error)}`);
      }
    } finally {
      if (ticket === auditSearchId.current) {
        setBusyRegion((current) => (current === "audit" ? null : current));
      }
    }
  }

  async function notify(label: string) {
    if (label === "Set up Round 1" || label === "Set up joining") {
      const heading = document.getElementById("seed-round-title");
      heading?.scrollIntoView({ block: "start" });
      window.requestAnimationFrame(() => document.getElementById("seed-deadline")?.focus());
      setToast(
        label === "Set up joining"
          ? "Choose the starter pack and when joining closes, then open joining."
          : "Choose the starter pack and the Round 1 deadline, then open Round 1.",
      );
      return;
    }
    if (label === "Open event setup" || label === "Start setup") {
      setToast(null);
      setView("setup");
      return;
    }
    if (label === "Open participation settings" || label === "Open claim cap settings") {
      const target = label === "Open participation settings" ? "handoff-policy" : "queue-claims";
      if (label === "Open participation settings") {
        const url = new URL(window.location.href);
        url.searchParams.set("advanced", "1");
        window.history.replaceState({}, "", url);
      }
      setView("setup");
      setToast(
        label === "Open participation settings"
          ? 'Set Participation to "Gaps allowed".'
          : "Change the claim cap.",
      );
      window.requestAnimationFrame(() => {
        document.getElementById(target)?.focus();
      });
      return;
    }
    if (
      label === "Connect the bot" ||
      label === "Map the reveal channel" ||
      label === "Choose the server and channels"
    ) {
      // The bot dialog holds the channel map, including the reveal channel.
      setView("settings");
      openBotDialog(label === "Connect the bot" ? undefined : "map");
      return;
    }
    if (label === "Open Mission control") {
      setView("mission");
      return;
    }
    if (label === "Reconnect in Settings") {
      // The Settings header owns the reconnect: the bot dialog cannot start it.
      setView("settings");
      return;
    }
    if (label === "Post the join message") {
      // The Draft card on mission control owns the post action.
      setView("mission");
      requestAnimationFrame(() => document.getElementById("post-join-message")?.focus());
      return;
    }
    if (label === "Upload the starter pack") {
      setCarriedUpload(true);
      setView("mission");
      return;
    }
    if (label === "Open schedule planner") {
      setView("plan");
      return;
    }
    if (label === "Review participants" || label === "Open participants") {
      setView("people");
      return;
    }
    if (label === "Open backups") {
      setView("settings");
      window.requestAnimationFrame(() => {
        const heading = document.getElementById("backups-title");
        heading?.scrollIntoView({ block: "start" });
        heading?.focus();
      });
      return;
    }
    if (
      label === "Open settings" ||
      label === "Connection settings" ||
      label === "Test connection" ||
      label === "Reconnect now"
    ) {
      setView("settings");
      return;
    }
    if (label === "Review decisions") {
      const heading = document.getElementById("decisions-title");
      heading?.scrollIntoView({ block: "start" });
      heading?.focus();
      setToast("Review the decisions below. Nothing moves until you choose.");
      return;
    }
    if (label === "Start queue") {
      try {
        const started = await startQueueEvent();
        // MSW-279: the start sends the first batch, so the toast says what
        // went out instead of asking for a batch that already left.
        setToast(
          started.offers > 0
            ? `The queue is open. The first batch went out: ${countOf(started.offers, "offer")}.`
            : "The queue is open. No one can get a track yet. Each batch goes out by itself.",
        );
        void refreshMission();
      } catch (error) {
        showError(`Could not start the queue. ${errorDetail(error)}`);
      }
      return;
    }
    if (label === "Send the next batch" || label === "Send now") {
      // The action id stays `dispatchQueueWave`; only the toast text says batch.
      try {
        const result = await dispatchQueueWave();
        setToast(
          result.offers > 0
            ? `Batch sent: ${countOf(result.offers, "offer")}.`
            : "Warning: no offer went out. No one can get a track now.",
        );
        void refreshMission();
      } catch (error) {
        showError(`Could not send the batch. ${errorDetail(error)}`);
      }
      return;
    }
    if (label === "Close joining" || label === "Close Round 1") {
      await closeRound1();
      return;
    }
    const round = /^Open Round (\d+)$/.exec(label);
    if (round) {
      const roundNo = Number(round[1]);
      if (roundNo < 2) {
        setToast("Open Round 1 from Mission control.");
        setView("mission");
        return;
      }
      try {
        const opened = await openRound(roundNo - 2);
        setToast(`Round ${roundNo} opened. ${countOf(opened.offers, "offer")} queued.`);
        void refreshMission();
      } catch (error) {
        showError(`Could not open the round. ${errorDetail(error)}`);
      }
      return;
    }
    setToast(demo ? PREVIEW_TRUTH : `Warning: “${label}” is not wired in this build.`);
  }

  function errorDetail(error: unknown) {
    const detail =
      typeof error === "string"
        ? error
        : error instanceof Error
          ? error.message
          : "The command failed.";
    // A preview build has no Tauri command layer. Never show that exception.
    return /reading 'invoke'|__TAURI|undefined is not an object/.test(detail)
      ? "This build cannot run that command."
      : detail;
  }

  /** The name a person sees, never the absolute path (MSW-254). */
  function fileName(path: string) {
    return path.split(/[\\/]/).pop() || path;
  }

  /** The last folder name, so a toast can name the place without a path. */
  function folderName(path: string) {
    const parts = path.split(/[\\/]/).filter(Boolean);
    return parts.length > 1 ? parts[parts.length - 2]! : "";
  }

  /** Focus a heading after a screen change has rendered it. */
  function focusWhenReady(selector: string, tries = 30) {
    requestAnimationFrame(() => {
      const element = document.querySelector<HTMLElement>(selector);
      if (!element) {
        if (tries > 0) {
          focusWhenReady(selector, tries - 1);
        }
        return;
      }
      element.scrollIntoView?.({ block: "start" });
      element.focus();
    });
  }

  async function handleGeneratePlan() {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      // The plan command returns the new plan: no second load.
      setPlan(await generatePlan());
      setToast("Schedule generated. Review the matrix before you lock it.");
      void refreshMission();
    } catch (error) {
      const detail =
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "Check the participants and seeds.";
      showError(`Could not generate the schedule. ${detail}`);
    }
  }

  async function handleRepairGroups() {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      const next = await repairGroups();
      setPlan(next);
      setToast(`Groups repaired. Plan v${next.version}.`);
    } catch (error) {
      showError(`Could not repair groups. ${errorDetail(error)}`);
    }
  }

  async function handleEditAssignment(
    round: number,
    trackCode: string,
    participantId: string,
    expectedVersion: number,
  ) {
    const next = await editPlanAssignment(round, trackCode, participantId, expectedVersion);
    setPlan(next);
    setToast("Schedule saved as a new version.");
  }

  // MSW-201: the host picks the file; the engine runs the same intake and
  // records the turn, the DM, and the audit entry.
  async function handleAddFile(participantId: string, path: string) {
    try {
      const turn = await addFileForParticipant(mission?.event?.id ?? "", participantId, path);
      setToast(
        turn.lateAddedByHost
          ? `File added for ${turn.displayName}. The turn was late.`
          : `File added for ${turn.displayName}.`,
      );
      void refreshMission();
    } catch (error) {
      // The reason stays next to the control the host used.
      throw typeof error === "string"
        ? error
        : error instanceof Error
          ? error.message
          : "The file was not added. Choose it again.";
    }
  }

  // MSW-246: one nudge for one turn. The person row keeps the result.
  async function handleNudge(userId: string): Promise<NudgeResult> {
    try {
      const result = await nudgePerson(userId);
      setToast(
        result.sent
          ? "One nudge sent. It says what is due, when, and the one file to send."
          : `Warning: ${result.reason ?? "The nudge was not sent."}`,
      );
      return result;
    } catch (error) {
      showError(`Could not send the nudge. ${errorDetail(error)}`);
      throw error;
    }
  }

  // MSW-246: one action for participants who actually need a nudge.
  async function handleNudgeNeeding(): Promise<number> {
    try {
      const sent = await nudgeNeeding();
      setToast(
        sent === 0
          ? "No one needs a nudge now."
          : `${sent} ${sent === 1 ? "nudge" : "nudges"} sent.`,
      );
      return sent;
    } catch (error) {
      showError(`Could not send the nudges. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handleCheckAddPerson(userId: string, name: string): Promise<AddPersonCheck> {
    return checkAddPerson(userId, name);
  }

  async function handleAddPerson(userId: string, name: string, seedPath?: string) {
    try {
      setPeople(await addPerson(userId, name, seedPath));
      setToast(
        `${name} is in for the ${mission?.event?.mode === "Queue" ? "turns" : "rounds"} ahead.`,
      );
      void refreshMission();
      // A new person voids the draft plan, so the planner must not keep it.
      void refreshPlan();
    } catch (error) {
      showError(`Could not add ${name}. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handleSetPaused(userId: string, paused: boolean) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      setPeople(await setParticipantPaused(userId, paused));
      setToast(paused ? "Participant paused." : "Participant resumed.");
      void refreshMission();
    } catch (error) {
      const detail =
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The participant was not changed.";
      showError(`Could not update the participant. ${detail}`);
      void refreshPeople();
    }
  }

  async function handleSetClaimCap(userId: string, claimCap: number) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      setPeople(await setClaimCap(userId, claimCap));
      // R3 #11: rounds mode says "tracks to edit", not the queue's cap.
      if (mission?.event?.mode === "Queue") {
        setToast(`Claim cap set to ${claimCap}. The next batch uses it.`);
      } else {
        setToast(`Tracks to edit set to ${claimCap}. Generate the schedule again.`, {
          label: "Go to Schedule",
          onClick: () => setView("plan"),
        });
      }
    } catch (error) {
      const words = capWords(mission?.event?.mode);
      const detail =
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : words.unchanged;
      showError(`Could not change the ${words.column.toLowerCase()}. ${detail}`);
      throw error;
    }
  }

  async function handleLeaveChange(userId: string, leave: boolean) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      if (leave) {
        setPeople(await markParticipantLeft(userId));
        setToast("The person left the event.");
      } else {
        setPeople(await restoreParticipant(userId));
        setToast("The bot asks the participant to confirm the return.");
      }
      void refreshMission();
    } catch (error) {
      showError(`Could not update the participant. ${errorDetail(error)}`);
      void refreshPeople();
      throw error;
    }
  }

  async function handleRestoreRemoved(userId: string) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      setPeople(await restoreRemovedParticipant(userId));
      setToast("The person is back in the event. The audit log records this.");
      void refreshMission();
    } catch (error) {
      showError(`Could not restore the participant. ${errorDetail(error)}`);
      void refreshPeople();
      throw error;
    }
  }

  async function handleAddAvailability(
    participantId: string,
    startsAt: number,
    endsAt: number,
    note: string,
  ) {
    try {
      setPeople(await addAvailability(participantId, startsAt, endsAt, note));
      setToast("Away range saved. Planned turns stay; move one in the schedule if they overlap.");
    } catch (error) {
      showError(`Could not save the away range. ${errorDetail(error)}`);
    }
  }

  async function handleRemoveAvailability(id: string) {
    try {
      setPeople(await removeAvailability(id));
      setToast("Away range removed.");
    } catch (error) {
      showError(`Could not remove the away range. ${errorDetail(error)}`);
    }
  }

  async function handleLoadFillInReview(trackCode: string, roundNo: number) {
    return loadFillInReview(trackCode, roundNo);
  }

  async function handleAssignFillIn(
    trackCode: string,
    roundNo: number,
    participantId: string,
    dueAt?: number,
  ) {
    try {
      await assignFillIn(trackCode, roundNo, participantId, dueAt);
      setToast("The offer is queued. The track waits until the person claims it.");
      void refreshMission();
      void refreshPlan();
    } catch (error) {
      showError(`Could not send the offer to take the track. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handlePassFillIn(trackCode: string, roundNo: number) {
    try {
      await passFillIn(trackCode, roundNo);
      setToast(
        mission?.event?.mode === "Queue"
          ? "Track passed unchanged. The queue continues."
          : "Track passed unchanged. The next round opens normally.",
      );
      void refreshMission();
      void refreshPlan();
    } catch (error) {
      showError(`Could not pass the track. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handleStartFillInList(
    trackCode: string,
    roundNo: number,
    participantIds: string[],
  ) {
    try {
      const result = await startFillInList(trackCode, roundNo, participantIds);
      setToast(
        result.offeredTo
          ? "List saved. The bot asks people in that order."
          : result.status === "exhausted"
            ? result.decisionOpened
              ? "Nobody on the list can take it. A host decision is open."
              : "Nobody on the list can take it. The track passes unchanged."
            : "List saved. The bot offers the track to the first person on the list.",
      );
      void refreshMission();
      void refreshPlan();
    } catch (error) {
      showError(`Could not save the list. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handleDecision(decision: Decision, action: string, chosenHours?: number) {
    // MSW-277: the preview applies a moved or a kept deadline and nothing else.
    // The debug line is gone; a preview that cannot apply an action says so.
    if (
      demo &&
      !(
        decision.kind === "Deadline" &&
        decision.assignmentId &&
        (action === "extend" || action === "ignore")
      )
    ) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      if (decision.kind === "Outage" && decision.decisionId) {
        const moved = await extendAfterOutage(decision.decisionId);
        setToast(
          `${moved} ${plural(moved, "deadline", "deadlines")} moved by the outage length. Each person editing gets one message.`,
        );
      } else if (decision.kind === "Expiry" && decision.decisionId) {
        await decideExpiry(decision.decisionId, action);
        // D-117: an old expiry card only closes.
        setToast("The expiry is closed with no change.");
      } else if (decision.kind === "Restore" && decision.holderId) {
        await answerRestore(decision.holderId, action === "restore");
        setToast(
          action === "restore"
            ? "The person is back in the event."
            : "The restore ask is declined.",
        );
      } else if (decision.kind === "Extension" && decision.decisionId) {
        const status = await decideExtension(
          decision.decisionId,
          action === "approve",
          "Host decision",
        );
        setToast(
          status === "approved"
            ? "Extension approved."
            : status === "pending"
              ? "The extension request is still open."
              : "Warning: the extension was refused.",
        );
      } else if (decision.assignmentId) {
        // D-098: the deadline card sends the length that the host chose.
        const hours =
          action === "extend"
            ? (chosenHours ?? durationOf("extend-turn-deadline").defaultHours)
            : 0;
        await decideDeadline(decision.assignmentId, action, hours, "Host decision");
        const flow = mission?.event?.fillInFlow ?? "host_appoints";
        // D-113: the toast names the seed owner, never the code.
        const track = capital(
          decision.trackCode ? trackName(trackNames, decision.trackCode) : "the turn",
        );
        setToast(
          action === "missed"
            ? mission?.event?.mode === "Queue"
              ? mission.queueOverview?.stopped
                ? `The queue is stopped, so ${track} stays out.`
                : `${track} goes back to the queue.`
              : flow === "auto_chain"
                ? `${track} moves on to its next person.`
                : `${track} has no one now. Choose a fill-in, or pass the track on unchanged.`
            : action === "extend"
              ? `${track} has ${countOf(hours, "more hour")}.`
              : "Deadline kept open.",
        );
      }
      void refreshMission();
      // The reveal gate reads the same turns. Refresh it now, or a resolved
      // turn keeps Publish off until the 30 s poll (R7 #6).
      void refreshReveal();
    } catch (error) {
      showError(`Could not apply the decision. ${errorDetail(error)}`);
      void refreshMission();
      void refreshReveal();
    }
  }

  async function handleSendOutageNote(decision: Decision) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    if (!decision.decisionId) {
      return;
    }
    try {
      const queued = await sendOutageNote(decision.decisionId);
      if (queued) {
        setToast(
          "The bot posts the note in the announcement channel. People who ran /swap join during the outage run it again.",
        );
      } else {
        setToast("Warning: Map the announcement channel in Settings first.", {
          label: "Open Settings",
          onClick: () => setView("settings"),
        });
      }
    } catch (error) {
      showError(`Could not send the note. ${errorDetail(error)}`);
    }
  }

  async function handleStartEvent(acceptEmptyCells = false) {
    if (demo) {
      setToast(PREVIEW_TRUTH);
      return;
    }
    try {
      await startEvent(acceptEmptyCells);
      setToast("Schedule locked. Open Round 2 when you are ready.", {
        label: "Go to Mission control",
        onClick: () => setView("mission"),
      });
      void refreshPlan();
      void refreshMission();
    } catch (error) {
      const detail =
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "Check the participants and schedule.";
      showError(`Could not start the event. ${detail}`);
    }
  }

  async function handleLoadHandover() {
    return loadHandover();
  }

  async function handleExportHandover(format: "csv" | "html") {
    const extension = format === "csv" ? "csv" : "html";
    try {
      // MSW-277: a preview has no save dialog and no writer, so it writes the
      // sheet the page already shows through the browser's own download.
      if (demo) {
        const sheet = await loadHandover();
        downloadText(
          `monsquaz-handover.${extension}`,
          demoHandoverFile(sheet, format),
          format === "csv" ? "text/csv" : "text/html",
        );
        setToast(
          format === "csv"
            ? "Handover CSV saved to your downloads."
            : "Printable handover page saved to your downloads.",
        );
        return true;
      }
      const path = await saveDialog({
        defaultPath: `monsquaz-handover.${extension}`,
        filters:
          format === "csv"
            ? [{ name: "CSV", extensions: ["csv"] }]
            : [{ name: "Printable page", extensions: ["html"] }],
      });
      if (!path) {
        return false;
      }
      await exportHandover(path, format);
      setToast(format === "csv" ? "Handover CSV saved." : "Printable handover page saved.");
      return true;
    } catch (error) {
      setToast(`Could not save the handover sheet. ${errorDetail(error)}`);
      return false;
    }
  }

  async function handleExportReveal() {
    try {
      const path = await saveDialog({
        defaultPath: "monsquaz-reveal.zip",
        filters: [{ name: "ZIP", extensions: ["zip"] }],
      });
      if (!path) {
        return;
      }
      const saved = await exportRevealZip(path);
      // MSW-254: the host chose the folder, so the name is the news. A raw
      // absolute path is implementation detail and unreadable in a toast.
      const folder = folderName(saved);
      setToast(
        folder
          ? `Reveal ZIP saved as ${fileName(saved)} in ${folder}.`
          : `Reveal ZIP saved as ${fileName(saved)}.`,
      );
    } catch (error) {
      showError(`Could not export the reveal. ${errorDetail(error)}`);
    }
  }

  async function handleSetTrackTitle(trackCode: string, title: string) {
    try {
      setRevealPackage(await setTrackTitle(trackCode, title));
    } catch (error) {
      showError(`Could not save the title. ${errorDetail(error)}`);
      throw error;
    }
  }

  /**
   * MSW-254: the one publish path. Mission control and the Reveal tab both
   * confirm with the same dialog and both land here.
   */
  async function publishReveal(albumLink?: string): Promise<PublishResult> {
    try {
      const revealed = await revealEvent(albumLink);
      if (!revealed.published) {
        // The reveal show owns the turn list. Show it with the engine's
        // refusal, so a mission publish that races a new turn still explains
        // itself (MSW-254).
        const packageData = await loadRevealPackage(scenario);
        const blockers =
          revealed.blocked.length > 0 ? revealed.blocked : (packageData?.publishBlockers ?? []);
        if (packageData) {
          setRevealPackage({
            ...packageData,
            publishBlockers: blockers,
          });
        }
        // A refusal without a blocker used to close the dialog with no word
        // (R7 #1). Never leave the host without a reason.
        if (blockers.length === 0) {
          setToast("Could not publish the reveal. Open the Reveal show and try again.");
        }
        setView("reveal");
        return { published: false, blocked: blockers };
      }
      // The screen reports the package's own publish state. Forcing
      // `published` here once claimed a reveal that the package still
      // showed as a preview (MSW-243).
      const packageData = await loadRevealPackage(scenario);
      if (packageData) {
        setRevealPackage(packageData);
      }
      if (!packageData?.published) {
        return {
          published: false,
          blocked: packageData?.publishBlockers ?? [],
        };
      }
      setToast("Reveal published to the reveal channel.");
      setView("reveal");
      // R13/R14: the revealed stage is known now. Apply it at once, so a host
      // who opens Participants immediately never sees the pre-reveal actions.
      setPeople((current) =>
        current?.event
          ? { ...current, event: { ...current.event, stage: "Reveal", phase: "revealed" } }
          : current,
      );
      // R13: Participants must see the revealed stage, so Leave, Remove,
      // Link, Add file, and their deep links close without a reload.
      void refreshPeople();
      // Mission control still shows the pre-reveal next step until it loads
      // again. Refresh it quietly; the reveal view is already current.
      void loadMissionControl(scenario)
        .then(setMission)
        .catch(() => undefined);
      return { published: true, blocked: [] };
    } catch (error) {
      showError(`Could not reveal the event. ${errorDetail(error)}`);
      throw error;
    }
  }

  async function handleCreateEvent(draft: EventDraft) {
    if (createBusy.current) {
      return;
    }
    createBusy.current = true;
    try {
      const created = await createEvent(draft);
      setToast(
        demo
          ? `Preview: ${created.name} is ready. No Discord message was sent.`
          : `${created.name} is ready.`,
      );
      setView("mission");
      // A new event replaces every page: a full load is the right load.
      reloadView();
    } catch (error) {
      showError(`Could not create the event. ${errorDetail(error)}`);
    } finally {
      createBusy.current = false;
    }
  }

  async function handleSaveSetup(draft: EventDraft) {
    try {
      const saved = await saveEventSettings(draft);
      setSetup(saved);
      setSetupProblem(null);
      setToast("Settings saved.");
      void refreshMission();
    } catch (error) {
      const detail = errorDetail(error);
      setSetupProblem(detail);
      setToast(`Could not save the settings. ${detail}`);
    }
  }

  async function handleUploadPack(path: string) {
    const pack = await uploadPack(path);
    // The join message names the pack. Reload the mission so the draft the
    // host reads next already includes it, and the setup review rows too.
    void refreshMission({ quiet: true });
    if (setup) {
      void loadSetup(scenario)
        .then(setSetup)
        .catch(() => undefined);
    }
    return pack;
  }

  async function handleOpenSeedRound(deadlineAt: number, channelId: string | null) {
    // D-116: classic names the round; queue mode names the signup.
    const step = mission?.event?.mode === "Queue" ? "joining" : "Round 1";
    try {
      await openSeedRound(deadlineAt, channelId ?? settings?.announcementChannelId ?? null);
      setToast(
        // D-117: the pack is optional; only an uploaded pack is delivered.
        !mission?.event?.packId
          ? `${capital(step)} is open.`
          : `${capital(step)} is open. The starter pack is queued for delivery.`,
      );
      void refreshMission();
    } catch (error) {
      showError(`Could not open ${step}. ${errorDetail(error)}`);
    }
  }

  async function handleReopenSeedRound(deadlineAt: number) {
    const step = mission?.event?.mode === "Queue" ? "joining" : "Round 1";
    try {
      const result = await reopenSeedRound(deadlineAt);
      const setAside =
        result.voidedPlan != null ? ` The draft schedule v${result.voidedPlan} was set aside.` : "";
      setToast(
        `${capital(step)} is open again.${setAside} The join message works until the new deadline.`,
      );
      void refreshMission();
    } catch (error) {
      showError(`Could not reopen ${step}. ${errorDetail(error)}`);
    }
  }

  /**
   * D-122: rounds mode closes Round 1 (and joining with it); the queue
   * closes joining. The toast and the error name the same step.
   */
  async function closeRound1() {
    const queue = mission?.event?.mode === "Queue";
    try {
      const result = await lockRoster();
      // D-117: a signup with no Round 1 track is dropped at the close.
      setToast(
        `${queue ? "Joining closed" : "Round 1 closed. Joining is closed too"}. ${result.active} active.${
          result.dropped > 0
            ? ` ${countOf(result.dropped, "person", "people")} without a first track left the event and got one message.`
            : ""
        }`,
      );
      void refreshMission();
      // The close drops people without a seed: the roster must show it.
      void refreshPeople();
    } catch (error) {
      showError(`Could not close ${queue ? "joining" : "Round 1"}. ${errorDetail(error)}`);
    }
  }

  async function handleCloseSeedRound() {
    await closeRound1();
  }

  async function handleExtendSeedDeadline(deadlineAt: number) {
    try {
      await extendSeedDeadline(deadlineAt);
      const noun = mission?.event ? deadlineNoun(mission.event) : "Round 1 deadline";
      setToast(`${capital(noun)} moved. The new time is in the audit log.`);
      void refreshMission();
    } catch (error) {
      const noun = mission?.event ? deadlineNoun(mission.event) : "Round 1 deadline";
      showError(`Could not move the ${noun}. ${errorDetail(error)}`);
    }
  }

  async function handleDecideLateSeed(id: string, accept: boolean) {
    try {
      await decideLateSeed(id, accept, accept ? "host approved" : "host declined");
      setToast(accept ? "Late seed accepted." : "Late seed declined.");
      void refreshMission();
    } catch (error) {
      showError(`Could not decide the late seed. ${errorDetail(error)}`);
    }
  }

  /** MSW-113: pause the whole event, then show what the pause moved. */
  async function handlePauseEvent() {
    try {
      const result = await pauseEvent();
      setToast(
        result.changed
          ? "Event paused. Deadlines are on hold."
          : (result.reason ?? "The event is already paused."),
      );
      void refreshMission();
    } catch (error) {
      showError(`Could not pause the event. ${errorDetail(error)}`);
    }
  }

  /** MSW-113: resume, and name the pause length every deadline moved by. */
  async function handleResumeEvent() {
    try {
      const result = await resumeEvent();
      setToast(
        result.changed
          ? result.shiftSecs > 0
            ? `Event resumed. Every open deadline moved by ${
                result.shiftSecs < 60 ? "less than a minute" : formatDuration(result.shiftSecs)
              }.`
            : "Event resumed. No deadline moved."
          : (result.reason ?? "The event is not paused."),
      );
      void refreshMission();
    } catch (error) {
      showError(`Could not resume the event. ${errorDetail(error)}`);
    }
  }

  /** D-125: stop the queue. Open offers and claimed turns finish. */
  async function handleStopQueue() {
    try {
      const result = await stopQueueEvent();
      if (result.alreadyStopped) {
        setToast("Warning: the queue was already stopped.");
        void refreshMission();
        void refreshReveal();
        return;
      }
      // D-127: the open turns and the tracks that were still out are two
      // different counts. A track with no live turn does not finish anything.
      const pausedStop = mission?.event?.stage === "Paused";
      const open =
        result.openTurns > 0
          ? pausedStop
            ? `${countOf(result.openTurns, "open turn")} ${
                result.openTurns === 1 ? "waits" : "wait"
              } for the resume.`
            : `${countOf(result.openTurns, "open turn")} ${
                result.openTurns === 1 ? "finishes" : "finish"
              }.`
          : null;
      const out =
        result.tracksOut > 0
          ? `${countOf(result.tracksOut, "track")} ${
              result.tracksOut === 1 ? "was" : "were"
            } not finished.`
          : null;
      const titles =
        result.titlesAsked > 0
          ? `${countOf(result.titlesAsked, "final editor")} ${
              result.titlesAsked === 1 ? "was" : "were"
            } asked to name a track${
              !pausedStop && result.titleDueAt
                ? ` by ${formatInstant(
                    result.titleDueAt,
                    mission?.event?.hostTimezone ?? settings?.timezone,
                  )}`
                : ""
            }.${pausedStop ? " The title deadline moves with the resume." : ""}`
          : null;
      setToast(["Queue stopped.", open, out, titles].filter(Boolean).join(" "));
      void refreshMission();
      // D-126: the stop changes what blocks the reveal. Refresh the package
      // now, so Publish either enables or shows the open turns at once.
      void refreshReveal();
    } catch (error) {
      showError(`Could not stop the queue. ${errorDetail(error)}`);
    }
  }

  /** MSW-124: keep a seed, or ask that person for a new one. */
  async function handleDecideSeedReview(trackCode: string, keep: boolean) {
    try {
      await decideSeedReview(trackCode, keep);
      const track = trackName(trackNames, trackCode);
      setToast(keep ? `${capital(track)} kept.` : `Asked for a new file for ${track}.`);
      void refreshMission();
    } catch (error) {
      showError(`Could not decide the seed. ${errorDetail(error)}`);
    }
  }

  async function handleMoveRoundDeadline(roundNo: number, deadlineAt: number, reason: string) {
    try {
      await moveRoundDeadline(roundNo, deadlineAt, reason);
      setToast(`Round ${roundNo} deadline moved. Everyone on the round deadline was notified.`);
      void refreshMission();
    } catch (error) {
      showError(`Could not move the deadline. ${errorDetail(error)}`);
    }
  }

  function changeTheme(next: HostSettings["theme"]) {
    setThemeChoice(next);
    if (!settings) {
      return;
    }
    const updated = { ...settings, theme: next };
    setSettings(updated);
    // A theme press is a finished choice. Save it alone when no other edit
    // waits, so it survives a restart. With other edits, the Settings form
    // saves it with them.
    if (dirty) {
      return;
    }
    const token = ++themeSave.current;
    void saveSettings(updated)
      .then((saved) => {
        if (themeSave.current !== token) {
          return;
        }
        setSettings((current) => (current ? { ...current, theme: saved.theme } : current));
        setOriginalSettings((current) => (current ? { ...current, theme: saved.theme } : current));
      })
      .catch(() => setDirty(true));
  }

  function toggleTheme() {
    changeTheme(resolvedTheme === "dark" ? "light" : "dark");
  }

  async function persistSettings() {
    if (!settings || saving) {
      return;
    }
    setSaving(true);
    try {
      const saved = await saveSettings(settings);
      const withHealth = { ...saved, gateway: settings.gateway };
      setSettings(withHealth);
      setOriginalSettings(withHealth);
      setDirty(false);
      setToast("Settings saved on this computer.");
      focusMainHeading();
    } catch (error) {
      showError(
        `Could not save settings. ${describeHostError(error).message} Your changes are still here.`,
      );
    } finally {
      setSaving(false);
    }
  }

  function resetSettings() {
    if (!originalSettings) {
      return;
    }
    setSettings(originalSettings);
    setThemeChoice(originalSettings.theme);
    setDirty(false);
    setToast("Settings reset to the last saved values.");
    focusMainHeading();
  }

  function retry() {
    if (scenario === "error") {
      setStatus("error");
      return;
    }
    reloadView();
  }

  const topbarLabel =
    status === "loading"
      ? "Loading"
      : status === "error"
        ? "Not started"
        : mission?.event
          ? "Event"
          : null;
  const hasEvent = Boolean(mission?.event);
  const topbarTitle =
    status === "error"
      ? "Not loaded"
      : (mission?.event?.name ?? (status === "loading" ? "Loading event…" : "No event yet"));

  const content: ReactNode =
    view === "help" ? (
      <HelpView page={helpPage} onPage={setHelpPage} />
    ) : status === "loading" ? (
      view === "mission" ? (
        <MissionControlSkeleton />
      ) : view === "setup" ? (
        <SetupSkeleton />
      ) : view === "people" ? (
        <PeopleSkeleton />
      ) : view === "plan" ? (
        <PlannerSkeleton />
      ) : view === "reveal" ? (
        <RevealSkeleton />
      ) : view === "settings" ? (
        <SettingsSkeleton />
      ) : (
        <AuditLogSkeleton />
      )
    ) : status === "error" ? (
      // The view keeps its title, so the host knows where the error is. One
      // sentence names the page that did not load.
      <div className="view">
        <PageHeader title={viewTitles[view]} description="Nothing was changed." />
        <ErrorState
          title={`${viewTitles[view]} could not load`}
          code={errorCode}
          detail={startDetail}
          onRetry={retry}
          headingLevel={2}
        />
      </div>
    ) : view === "mission" && mission ? (
      <MissionControlView
        data={mission}
        bot={bot}
        timezone={eventZone}
        botConfigured={settings ? settings.botConfigured : true}
        channelsReady={channelsReady}
        onAction={notify}
        onDecision={handleDecision}
        onSendRejoinNote={(item) => {
          if (item.decision) {
            void handleSendOutageNote(item.decision);
          }
        }}
        onAddFile={handleAddFile}
        onNavigate={(next) => setView(next)}
        onUploadPack={handleUploadPack}
        onOpenSeedRound={handleOpenSeedRound}
        onCloseSeedRound={handleCloseSeedRound}
        onReopenSeedRound={handleReopenSeedRound}
        onExtendSeedDeadline={handleExtendSeedDeadline}
        onDecideLateSeed={handleDecideLateSeed}
        onMoveRoundDeadline={handleMoveRoundDeadline}
        onPauseEvent={handlePauseEvent}
        onResumeEvent={handleResumeEvent}
        onStopQueue={handleStopQueue}
        onDecideSeedReview={handleDecideSeedReview}
        onPostJoinMessage={postJoinMessage}
        channelWarning={revealChannelWarningText}
        channelMissing={settings !== null && !settings.revealChannelName}
        onLoadFillInReview={handleLoadFillInReview}
        onAssignFillIn={handleAssignFillIn}
        onPassFillIn={handlePassFillIn}
        onStartFillInList={handleStartFillInList}
        carriedFillIn={carriedFillIn}
        carriedUpload={carriedUpload}
        onUploadTaken={() => setCarriedUpload(false)}
        onCarryTaken={() => setCarriedFillIn(null)}
        onLoadHandover={handleLoadHandover}
        onExportHandover={handleExportHandover}
        publish={{
          album: revealPackage?.album ?? [],
          blockers: revealPackage?.publishBlockers ?? [],
          albumBytes: revealPackage?.albumBytes ?? null,
          uploadLimit: revealPackage?.uploadLimit ?? null,
          posts: revealPackage?.posts ?? [],
          onSetTitle: handleSetTrackTitle,
          onPublish: publishReveal,
          onReviewTurns: () => {
            setView("reveal");
            focusWhenReady("#publish-blockers-title");
          },
        }}
      />
    ) : view === "setup" && setup ? (
      <SetupView
        data={setup}
        timezone={eventZone}
        readiness={setupReadiness}
        bot={bot}
        onAction={notify}
        problem={setupProblem}
        onCreate={handleCreateEvent}
        onSave={handleSaveSetup}
      />
    ) : view === "people" && people ? (
      <PeopleView
        data={people}
        onAction={notify}
        onSetPaused={handleSetPaused}
        onSetClaimCap={handleSetClaimCap}
        onLeaveChange={handleLeaveChange}
        onRestoreRemoved={handleRestoreRemoved}
        onCarryFillIn={(target) => {
          setCarriedFillIn(target);
          setView("mission");
        }}
        onAddAvailability={handleAddAvailability}
        onRemoveAvailability={handleRemoveAvailability}
        onAddFile={handleAddFile}
        onNudge={handleNudge}
        onNudgeNeeding={handleNudgeNeeding}
        onCheckAddPerson={handleCheckAddPerson}
        onAddPerson={handleAddPerson}
        onRosterChanged={(next) => {
          // Keep the shell's copy in step, or Mission → Participants reverts
          // to the roster from before the action. The mission totals read the
          // same event, so refresh them too.
          setPeople(next);
          void refreshMission({ quiet: true });
        }}
        onOpenSettings={() => setView("settings")}
        onRefresh={() => void refreshPeople()}
        timezone={eventZone}
        queueStopped={mission?.queueOverview?.stopped === true}
        queueDone={mission?.queueOverview?.done === true}
      />
    ) : view === "plan" && mission?.event?.mode === "Queue" && mission.queueOverview ? (
      <QueueView
        event={mission.event}
        overview={mission.queueOverview}
        timezone={eventZone}
        onAction={notify}
        onStopQueue={handleStopQueue}
        onResumeEvent={handleResumeEvent}
        onOpenReveal={() => setView("reveal")}
        onOpenMission={() => setView("mission")}
      />
    ) : view === "plan" && plan ? (
      <PlannerView
        data={plan}
        timezone={eventZone}
        onAction={notify}
        onGeneratePlan={handleGeneratePlan}
        onEditAssignment={handleEditAssignment}
        onLoadCandidates={loadPlanEditCandidates}
        onLoadFillInReview={handleLoadFillInReview}
        onAssignFillIn={handleAssignFillIn}
        onPassFillIn={handlePassFillIn}
        onStartFillInList={handleStartFillInList}
        onRepairGroups={handleRepairGroups}
        onStartEvent={handleStartEvent}
        onRedactionChange={setRedactionPreview}
        onLoadHandover={handleLoadHandover}
        onExportHandover={handleExportHandover}
        release={
          mission?.queueOverview
            ? {
                wave: mission.queueOverview.nextWave,
                at: mission.queueOverview.nextReleaseAt,
              }
            : null
        }
      />
    ) : view === "reveal" && revealPackage ? (
      <RevealView
        data={revealPackage}
        streamSafe={hideNames}
        channelWarning={revealChannelWarningText}
        revealChannelName={settings?.revealChannelName}
        channelMissing={settings !== null && !settings.revealChannelName}
        audio={mission?.audio}
        onStreamSafeChange={(hidden) => {
          revealHideChosen.current = true;
          setHideNames(hidden);
        }}
        onAction={(message) => {
          if (message === "Open event setup") {
            void notify(message);
          } else if (message === "Open Mission control" || message === "Back to mission control") {
            setView("mission");
          } else {
            setToast(message);
          }
        }}
        onExport={handleExportReveal}
        onGoToMission={(blocker) => {
          setView("mission");
          setToast(blocker.message);
          if (!blocker.trackCode) {
            requestAnimationFrame(() => {
              document.querySelector<HTMLElement>(".next-call button, .queue-row button")?.focus();
            });
            return;
          }
          // The turn may render on the next frames while mission control
          // loads. Wait for the card, then focus its first control.
          const selector = `[data-turn="${blocker.roundNo ?? ""}:${blocker.trackCode}"]`;
          let tries = 0;
          const focusTurn = () => {
            const turn = document.querySelector<HTMLElement>(selector);
            const button = turn?.querySelector<HTMLElement>("button");
            if (button) {
              button.focus();
              turn?.scrollIntoView?.({ block: "center" });
              return;
            }
            if (tries++ < 30) {
              requestAnimationFrame(focusTurn);
            }
          };
          requestAnimationFrame(focusTurn);
        }}
        onStopQueue={handleStopQueue}
        mode={mission?.event?.mode}
        event={mission?.event}
        queue={mission?.queueOverview}
        pendingLateSeeds={mission?.lateSeeds.length ?? 0}
        decisions={mission?.decisions}
        onDecision={(decision, action, hours) => {
          void handleDecision(decision, action, hours);
        }}
        onSetTitle={handleSetTrackTitle}
        onAddComment={async (trackCode, participantId, kind, body) => {
          try {
            setRevealPackage(await addTrackComment(trackCode, participantId, kind, body));
          } catch (error) {
            showError(`Could not add the comment. ${errorDetail(error)}`);
            throw error;
          }
        }}
        onRedact={async (commentId) => {
          try {
            setRevealPackage(await redactTrackComment(commentId));
          } catch (error) {
            showError(`Could not redact the comment. ${errorDetail(error)}`);
            throw error;
          }
        }}
        onPublish={publishReveal}
      />
    ) : view === "settings" && settings ? (
      <SettingsView
        settings={settings}
        bot={bot}
        audio={mission?.audio}
        dirty={dirty}
        onSettings={(next) => {
          setSettings(next);
          setDirty(true);
        }}
        onSave={persistSettings}
        onTheme={changeTheme}
        onConfigureBot={(intent) => openBotDialog(intent)}
        onDiscard={resetSettings}
        onTestNotification={async () => {
          try {
            setToast(await sendTestNotification());
          } catch (error) {
            showError(
              error instanceof Error && error.message.startsWith("Notifications")
                ? error.message
                : "Could not send the test notification.",
            );
          }
        }}
        onRestored={() => {
          if (!demo) {
            reloadView();
          }
        }}
        // The reload unmounts Settings, so the warning must outlive it. A
        // Warning prefix gives it the tone that does not time out.
        onNotice={(text) => setToast(`Warning: ${text}`)}
        onReconnected={(next) => {
          setBotStopped(false);
          setSettings((current) => (current ? mergeBotSettings(current, next) : next));
          setOriginalSettings((current) => (current ? mergeBotSettings(current, next) : current));
          setToast("The bot is starting with the saved key and channels.");
          void refreshMission({ quiet: true });
        }}
        onBotStopped={handleBotStopped}
        onBotLock={handleBotLock}
        onOpenDecisions={() => setView("mission")}
        onOpenPeople={() => setView("people")}
        onUnblocked={() => {
          // D-127: the People rows cache the blocked flag, so reload the
          // roster now and the Restore action is live when the host returns.
          void refreshPeople();
          void refreshMission({ quiet: true });
        }}
        backupRefresh={backupRefresh}
        deleteRefusal={
          (mission?.openRound && mission?.event?.seedRoundOpen !== true) ||
          (mission?.queueOverview?.openTurns ?? 0) > 0
            ? "Finish the open round or turn before you delete the event."
            : null
        }
        mode={mission?.event?.mode}
        eventName={mission?.event?.name}
      />
    ) : view === "audit" && audit ? (
      <>
        <AuditLogView
          entries={audit}
          total={auditTotal || audit.length}
          query={auditQuery}
          onQueryChange={setAuditQuery}
          onSearch={(query) => void searchAudit(query)}
          searching={busyRegion === "audit"}
          hasEvent={Boolean(mission?.event)}
          timezone={eventZone ?? localZone()}
          onExport={() => {
            // The export is complete even when the view shows one page.
            void (async () => {
              try {
                exportAuditCsv(await loadAllAuditLog(scenario));
                setToast("Audit log exported as CSV.");
              } catch (error) {
                showError(`Could not export the audit log. ${errorDetail(error)}`);
              }
            })();
          }}
          onNavigate={() => setView(mission?.event ? "mission" : "setup")}
        />
        {auditHasMore ? (
          <div className="view">
            <p className="muted">
              Showing {audit.length} of {auditTotal}{" "}
              {auditQuery.trim() ? "matching entries" : "entries"}, newest first.
            </p>
            <div>
              <Button
                variant="secondary"
                readOnlyAllowed
                disabled={busyRegion === "audit"}
                onClick={() => void loadOlderAudit()}
              >
                {busyRegion === "audit" ? "Loading older entries…" : "Load older"}
              </Button>
            </div>
          </div>
        ) : null}
      </>
    ) : hasEvent ? (
      <div className="view">
        <PageHeader title={viewTitles[view]} description="Nothing was changed." />
        <ErrorState
          title={`${viewTitles[view]} could not load`}
          code={errorCode}
          detail={startDetail}
          onRetry={retry}
        />
      </div>
    ) : (
      // With no event, a missing screen is an expected state, not a failure:
      // show the first-run guidance instead of the error state.
      <div className="view">
        <PageHeader
          title={viewTitles[view]}
          description="This page opens after you create an event."
        />
        <NoEventState onOpenSetup={() => setView("setup")} />
      </div>
    );

  const toastBody = toast ? (
    <div
      className={`toast toast--${toastTone(toast.text)}`}
      onPointerEnter={() => setToastHovered(true)}
      onPointerLeave={() => setToastHovered(false)}
      onFocus={() => setToastFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          setToastFocused(false);
        }
      }}
    >
      <Icon
        name={
          toastTone(toast.text) === "error" || toastTone(toast.text) === "warning"
            ? "alert"
            : "check"
        }
        size={18}
      />
      <span>{maskNames(trackNames, toast.text)}</span>
      {toast.action ? (
        <button
          type="button"
          className="toast__action"
          onClick={() => {
            const action = toast.action;
            setToast(null);
            action?.onClick();
          }}
        >
          {toast.action.label}
        </button>
      ) : null}
      <button
        type="button"
        className="toast__close"
        aria-label="Dismiss message"
        onClick={() => {
          setToast(null);
          focusMainHeading();
        }}
      >
        <Icon name="x" size={16} />
      </button>
    </div>
  ) : null;

  return (
    <>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <div
        className={`app${staticMode ? " app--static" : ""}${
          redactionPreview ? " app--redaction" : ""
        }`}
        data-app-status={status}
        data-theme={resolvedTheme}
      >
        <header className="topbar">
          <div className="brand">
            <BrandMark />
            <span className="brand__wordmark">Monsquaz Swap</span>
          </div>
          <div className="topbar__event">
            {topbarLabel ? <Eyebrow as="span">{topbarLabel}</Eyebrow> : null}
            <strong title={topbarTitle}>{topbarTitle}</strong>
          </div>
          <div className="topbar__actions">
            <button
              type="button"
              className="command-trigger"
              aria-keyshortcuts="Control+K"
              title={readOnly ? "Read-only until this computer takes over" : "Jump to (Ctrl K)"}
              disabled={readOnly}
              onClick={() => setPaletteOpen(true)}
            >
              <Icon name="search" size={16} />
              <span>Jump to</span>
              <kbd>Ctrl K</kbd>
            </button>
            <StatusMenu
              mission={mission}
              status={status}
              timezone={eventZone}
              bot={bot}
              initiallyOpen={initialStatusMenuOpen}
              onOpenSettings={() => setView("settings")}
            />
            {/* The reveal header carries the same switch with its confirm. */}
            {view === "reveal" ? null : (
              <button
                type="button"
                className="icon-button"
                aria-label="Hide names"
                aria-pressed={hideNames}
                data-read-only-allowed="true"
                title={
                  hideNames
                    ? "Seed owners and who edits what are hidden for screen sharing"
                    : "Hide seed owners and who edits what, for screen sharing"
                }
                onClick={() => setHideNames(!hideNames)}
              >
                <Icon name={hideNames ? "eye-off" : "eye"} size={18} />
              </button>
            )}
            <button
              type="button"
              className="icon-button"
              aria-label={
                resolvedTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"
              }
              title={resolvedTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
              onClick={toggleTheme}
            >
              <Icon name={resolvedTheme === "dark" ? "sun" : "moon"} size={18} />
            </button>
            <HelpMenu
              demo={demo}
              onOpenPalette={() => setPaletteOpen(true)}
              onOpenHelp={(page) => {
                setHelpPage(page);
                setView("help");
              }}
            />
          </div>
        </header>
        <PhaseStepper event={mission?.event} />
        <Sidebar
          view={view}
          onNavigate={setView}
          mission={mission}
          botConfigured={settings ? settings.botConfigured : true}
        />
        <main
          id="main"
          className="content"
          tabIndex={-1}
          aria-busy={busyRegion === view ? true : undefined}
        >
          {/* One banner on every view (MSW-271). It reuses the pause banner's
              8px stack, the only banner with the text rhythm the gate wants. */}
          {readOnly ? (
            <section
              className="banner banner--warn pause-banner"
              role="status"
              aria-labelledby="read-only-title"
              data-testid="read-only-banner"
            >
              <Icon name="alert" size={20} />
              <div>
                <p id="read-only-reason" className="visually-hidden">
                  {foreignLock
                    ? "This event is read-only because another computer owns it. Take over to change it on this computer."
                    : "This copy is older than the other computer's. Reload it, or take over to change the event here."}
                </p>
                <p>
                  <strong id="read-only-title">
                    {foreignLock
                      ? "Another computer owns this event."
                      : "This copy is older than the other computer's."}
                  </strong>{" "}
                  You can read everything here, but this computer cannot change the settings, the
                  rounds, the schedule, participants, or restore a backup.
                  {foreignLock ? (
                    <>
                      {" "}
                      {ownerName ? `Computer ${ownerName} was` : "The other computer was"} last seen{" "}
                      {botLock?.heartbeatAt
                        ? formatInstant(botLock.heartbeatAt, settings?.timezone)
                        : "recently"}
                      .
                    </>
                  ) : null}
                  {newerCopy ? (
                    <>
                      {" "}
                      The other computer's copy is newer and was last seen{" "}
                      {formatInstant(newerCopy.lastSeen, settings?.timezone)}.
                      {newerCopy.backupId
                        ? " Reload it here, or take over if the other computer stopped."
                        : " Take over only if the other computer stopped."}
                    </>
                  ) : null}
                </p>
                <div className="banner__actions">
                  {newerCopy?.backupId ? (
                    <Button
                      variant="secondary"
                      disabled={reloadBusy}
                      onClick={() => void handleReloadFromOwner()}
                    >
                      {reloadBusy ? "Reloading…" : "Reload from the other computer's copy"}
                    </Button>
                  ) : null}
                  <Button
                    id="read-only-takeover"
                    variant="secondary"
                    onClick={() => setTakeoverOpen(true)}
                  >
                    Take over
                  </Button>
                </div>
              </div>
            </section>
          ) : null}
          {/* While another computer owns the event every form control is off,
              and each one names the reason (MSW-271). A disabled fieldset does
              it natively, keeps the event facts in the accessibility tree, and
              leaves the reading order alone. */}
          <ReadOnlyContext.Provider value={readOnly ? "read-only-reason" : null}>
            <TrackNamesContext.Provider value={trackNames}>
              <fieldset
                ref={readOnlyGate}
                aria-describedby={readOnly ? "read-only-reason" : undefined}
              >
                {content}
              </fieldset>
            </TrackNamesContext.Provider>
          </ReadOnlyContext.Provider>
        </main>
        {/* Both live regions stay in the grid, empty until a message comes, so
            a screen reader announces the first message too. The toast takes its
            own row: it can never cover the page or a primary action. */}
        {/* An empty live region has no role: a permanent role="alert" would
            answer every alert query in the app. */}
        <div
          role={toast && toastTone(toast.text) !== "error" ? "status" : undefined}
          aria-live="polite"
          className="toast-region"
        >
          {toast && toastTone(toast.text) !== "error" ? toastBody : null}
        </div>
        <div
          role={toast && toastTone(toast.text) === "error" ? "alert" : undefined}
          className="toast-region"
        >
          {toast && toastTone(toast.text) === "error" ? toastBody : null}
        </div>
      </div>

      <CommandPalette
        open={paletteOpen && !readOnly}
        onClose={() => setPaletteOpen(false)}
        onNavigate={(next) => setView(next)}
        onAction={notify}
        onToggleTheme={toggleTheme}
        onOpenHelp={() => setView("help")}
        mode={mission?.event?.mode}
        botConfigured={botSetUp}
      />

      {takeoverOpen ? (
        <Dialog
          title="Take over this event?"
          labelledBy="takeover-title"
          describedBy="takeover-scope takeover-help"
          onClose={() => {
            if (!takeoverBusy) {
              setTakeoverOpen(false);
              setTakeoverTyped("");
              setTakeoverProblem(null);
            }
          }}
          closeDisabled={takeoverBusy}
          returnFocusId="read-only-takeover"
          busy={takeoverBusy}
          footer={
            <>
              <Button
                variant="secondary"
                disabled={takeoverBusy}
                onClick={() => {
                  setTakeoverOpen(false);
                  setTakeoverTyped("");
                  setTakeoverProblem(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                disabled={takeoverBusy || takeoverTyped.trim() !== "TAKE OVER"}
                onClick={() => void handleTakeOver()}
              >
                Take over
              </Button>
            </>
          }
        >
          <p id="takeover-scope">
            This computer becomes the owner of the event data. Take over only if the other computer
            stopped.
          </p>
          <p id="takeover-help">
            Stop the bot on the other computer first. Two bots for one event send duplicate
            messages. The app records the takeover.
          </p>
          <p className="dialog__warning" id="takeover-instructions">
            Type <code>TAKE OVER</code> in capital letters to continue.
          </p>
          <Field label="Confirmation" htmlFor="takeover-word">
            <input
              id="takeover-word"
              className="input"
              value={takeoverTyped}
              disabled={takeoverBusy}
              autoComplete="off"
              spellCheck={false}
              aria-invalid={takeoverTyped.length > 0 && takeoverTyped.trim() !== "TAKE OVER"}
              aria-describedby="takeover-scope takeover-instructions"
              onChange={(event) => setTakeoverTyped(event.target.value)}
            />
          </Field>
          {takeoverProblem ? (
            <p className="banner banner--danger" role="alert">
              {takeoverProblem.message}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {botDialogOpen && settings && !readOnly ? (
        <BotSetupDialog
          settings={settings}
          lockReason={botOffReason}
          replaceTokenOnOpen={botDialogIntent === "replace"}
          mapChannelsOnOpen={botDialogIntent === "map"}
          onSaved={(next) => {
            setBotStopped(false);
            setSettings((current) => (current ? mergeBotSettings(current, next) : next));
            setOriginalSettings((current) => (current ? mergeBotSettings(current, next) : next));
            setToast("Discord connection saved.");
          }}
          onClose={() => {
            setBotDialogOpen(false);
            setBotDialogIntent(null);
            if (!demo) {
              // The dialog changes the bot row and the channel map, not the
              // roster or the schedule. An unsaved form edit stays: the
              // saved bot fields already merged in onSaved.
              if (!dirty) {
                void refreshSettings();
              }
              void refreshMission();
            }
          }}
        />
      ) : null}
    </>
  );
}

export function mergeBotSettings(current: HostSettings, next: HostSettings): HostSettings {
  return {
    ...current,
    botConfigured: next.botConfigured,
    botIdentity: next.botIdentity,
    botOwnerId: next.botOwnerId,
    botOwnerName: next.botOwnerName,
    botMembersIntent: next.botMembersIntent,
    tokenStorage: next.tokenStorage,
    keychainError: false,
    guildId: next.guildId,
    guildName: next.guildName,
    announcementChannelId: next.announcementChannelId,
    announcementChannelName: next.announcementChannelName,
    revealChannelId: next.revealChannelId,
    revealChannelName: next.revealChannelName,
    hostChannelId: next.hostChannelId,
    hostChannelName: next.hostChannelName,
  };
}

type StepState = "done" | "current" | "next";

/**
 * Derive the lifecycle step states. The current step (▸) is the step that
 * needs the host now. While rounds run, no lifecycle step needs the host:
 * Setup, Participants, and Schedule are done and mission control carries the
 * phase. Reveal becomes current when the event is ready to reveal.
 */
export function lifecycleState(mission: MissionControl | null, botConfigured = true): StepState[] {
  // Before the mission loads, no step is known: a marker would point at the
  // wrong step on every loading screen.
  if (mission === null) {
    return lifecycleItems.map(() => "next");
  }
  const event = mission.event;
  // Before the bot exists, connecting it is the next step, not Setup.
  if (!event && !botConfigured) {
    return lifecycleItems.map(() => "next");
  }
  const stage = event?.stage;
  // D-124: in queue mode the Schedule review step is the Queue page, but the
  // Start queue action lives on Mission control. No nav item is current then.
  const queueScheduleReview = stage === "Schedule review" && event?.mode === "Queue";
  const revealReady =
    stage === "Reveal" ||
    mission?.nextAction?.actionLabel === "Reveal event" ||
    (stage === "Active" &&
      event !== undefined &&
      event !== null &&
      event.mode === "Classic" &&
      event.totalRounds > 0 &&
      event.round >= event.totalRounds &&
      mission?.decisions.length === 0);
  const current: number | null =
    !stage || stage === "Setup"
      ? 1
      : stage === "Join phase"
        ? 2
        : stage === "Schedule review"
          ? queueScheduleReview
            ? null
            : 3
          : stage === "Paused"
            ? // A paused signup is still joining: the next step is the roster.
              event?.seedRoundOpen
              ? 2
              : null
            : revealReady && stage !== "Reveal"
              ? 4
              : null;
  // A published reveal finishes every step.
  const doneThrough =
    stage === "Reveal" ? 4 : current === null ? (queueScheduleReview ? 2 : 3) : current - 1;
  return lifecycleItems.map((_, index) =>
    index + 1 === current ? "current" : index + 1 <= doneThrough ? "done" : "next",
  );
}

const viewTitles: Record<ViewKey, string> = {
  mission: "Mission control",
  audit: "Audit log",
  settings: "Settings",
  setup: "Event setup",
  people: "Participants",
  plan: "Schedule planner",
  reveal: "Reveal show",
  help: "Help",
};

/**
 * The short phase label in the stepper's words (R4 S3): "Setup", "Round 1" or
 * "Joining", "Schedule" or "Start queue", "Round 3", or "Revealed".
 */
export function phaseLabel(mission: MissionControl | null): string | null {
  const event = mission?.event;
  if (!event) {
    return null;
  }
  switch (event.stage) {
    case "Setup":
      return "Setup";
    case "Join phase":
      return event.mode === "Queue" ? "Joining" : "Round 1";
    case "Schedule review":
      return event.mode === "Queue" ? "Start queue" : "Schedule";
    // The Reveal stage starts when the host publishes.
    case "Reveal":
      return "Revealed";
    // A paused event carries no round: the pause covers every phase.
    case "Paused":
      return "Paused";
    default:
      if (event.mode === "Queue") {
        return "Queue";
      }
      return `Round ${event.round}`;
  }
}

function Sidebar({
  view,
  onNavigate,
  mission,
  botConfigured,
}: {
  view: ViewKey;
  onNavigate: (view: ViewKey) => void;
  mission: MissionControl | null;
  botConfigured: boolean;
}) {
  const states = lifecycleState(mission, botConfigured);
  const phase = phaseLabel(mission);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [moreSteps, setMoreSteps] = useState(false);

  // At 200% the event steps scroll sideways. Show a cue only while more
  // steps wait to the right, so a clipped label is never the only hint.
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) {
      return;
    }
    const update = () =>
      setMoreSteps(element.scrollWidth - element.clientWidth - element.scrollLeft > 2);
    update();
    element.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    observer?.observe(element);
    return () => {
      element.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
      observer?.disconnect();
    };
  }, [view, phase, mission]);

  const item = (target: ViewKey) => ({
    className: `nav-item${view === target ? " nav-item--active" : ""}`,
    "aria-current": view === target ? ("page" as const) : undefined,
    onClick: () => onNavigate(target),
  });

  return (
    <aside className="sidebar">
      <div className="sidebar__top">
        <nav className="nav" aria-label="Main">
          <button type="button" {...item("mission")} title="Mission control">
            <Icon name="compass" size={18} />
            <span className="nav-item__label">
              <span className="nav-item__label--wide">Mission control</span>
              <span className="nav-item__label--short">Mission</span>
            </span>
            {phase ? (
              <span className="nav-item__detail" aria-hidden="true">
                {phase}
              </span>
            ) : null}
          </button>
        </nav>
      </div>

      <div
        className={`sidebar__scroll${moreSteps ? " sidebar__scroll--more" : ""}`}
        ref={scrollRef}
      >
        <nav className="nav" aria-labelledby="nav-event-label">
          <Eyebrow as="h2" className="nav__eyebrow" id="nav-event-label">
            Event
          </Eyebrow>
          {lifecycleItems.map((entry, index) => {
            const state = states[index];
            const label =
              entry.view === "plan" && mission?.event?.mode === "Queue" ? "Queue" : entry.label;
            return (
              <button
                key={entry.view}
                type="button"
                {...item(entry.view)}
                aria-label={label}
                aria-description={
                  state === "done" ? "Step done" : state === "current" ? "Current step" : undefined
                }
                data-step={state}
              >
                <span className="nav-item__label">{label}</span>
                {state !== "next" ? (
                  <span
                    className={`nav-item__marker nav-item__marker--${state}`}
                    aria-hidden="true"
                  >
                    <Icon name={state === "done" ? "check" : "caret-right"} size={14} />
                  </span>
                ) : null}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="sidebar__bottom">
        <nav className="nav nav--footer" aria-label="Utilities">
          {utilityItems.map((entry) => (
            <button key={entry.view} type="button" {...item(entry.view)}>
              <Icon name={entry.icon} size={18} />
              <span className="nav-item__label">{entry.label}</span>
            </button>
          ))}
        </nav>
      </div>
    </aside>
  );
}

function useDismiss(
  open: boolean,
  setOpen: (next: boolean) => void,
  ref: RefObject<HTMLDivElement | null>,
) {
  useEffect(() => {
    if (!open) {
      return;
    }
    function onPointer(event: PointerEvent) {
      if (ref.current && !ref.current.contains(event.target as Node)) {
        setOpen(false);
      }
    }
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        setOpen(false);
        ref.current?.querySelector<HTMLButtonElement>("button")?.focus();
      }
    }
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open, setOpen, ref]);
}

function StatusMenu({
  mission,
  status,
  timezone,
  bot,
  initiallyOpen,
  onOpenSettings,
}: {
  mission: MissionControl | null;
  status: LoadStatus;
  timezone?: string;
  bot: BotState;
  initiallyOpen: boolean;
  onOpenSettings: () => void;
}) {
  const [open, setOpen] = useState(initiallyOpen);
  const ref = useRef<HTMLDivElement | null>(null);
  useDismiss(open, setOpen, ref);
  const health = mission?.bot;
  const event = mission?.event;
  const tone: StatusTone =
    status === "error" ? "danger" : status === "loading" ? "muted" : bot.tone;
  const botText = status === "loading" ? "Checking" : status === "error" ? "Not started" : bot.pill;

  return (
    <div className="menu-anchor" ref={ref}>
      <button
        type="button"
        className={`status-chip status-chip--${tone}`}
        data-bot-state={status === "ready" ? bot.kind : undefined}
        aria-expanded={open}
        aria-controls="status-popover"
        onClick={() => setOpen(!open)}
      >
        <Icon name={tone === "ok" ? "dot" : statusIcon(tone)} size={14} />
        <span>{botText}</span>
      </button>
      <span className="visually-hidden" role="status" aria-live="polite" aria-atomic="true">
        Bot {botText}
      </span>
      {open ? (
        <div className="popover" id="status-popover" role="region" aria-label="Bot health">
          <div className="popover__head">
            <strong>Bot health</strong>
            <StatusChip tone={tone}>{bot.chip}</StatusChip>
          </div>
          <p className="popover__detail">
            {status === "error" ? "The app did not start. The bot state is unknown." : bot.detail}
          </p>
          <dl className="popover__facts">
            <dt>Bot</dt>
            <dd>{health?.label ?? "Not configured"}</dd>
            <dt>Last check-in</dt>
            <dd>{health?.lastSeen ?? "None yet"}</dd>
            {event ? (
              <>
                <dt>Phase</dt>
                <dd>{phaseLabel(mission) ?? event.stage}</dd>
              </>
            ) : null}
            <dt>Event timezone</dt>
            <dd>{timezone ?? "System"}</dd>
          </dl>
          <div className="popover__foot">
            <Button
              variant="quiet"
              icon="settings"
              onClick={() => {
                setOpen(false);
                onOpenSettings();
              }}
            >
              Connection settings
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}

function HelpMenu({
  demo,
  onOpenPalette,
  onOpenHelp,
}: {
  demo: boolean;
  onOpenPalette: () => void;
  onOpenHelp: (page: HelpPageKey) => void;
}) {
  const [open, setOpen] = useState(
    () => new URLSearchParams(window.location.search).get("menu") === "help",
  );
  const ref = useRef<HTMLDivElement | null>(null);
  useDismiss(open, setOpen, ref);
  return (
    <div className="menu-anchor" ref={ref}>
      <button
        type="button"
        className="icon-button"
        aria-label="Open help"
        title="Open help"
        aria-expanded={open}
        aria-controls="help-popover"
        onClick={() => setOpen(!open)}
      >
        <Icon name="help" size={18} />
      </button>
      {open ? (
        <div className="popover" id="help-popover" role="region" aria-label="Help">
          <div className="popover__head">
            <strong>Monsquaz Swap</strong>
            <span className="code">v{packageInfo.version}</span>
          </div>
          <p className="popover__detail">
            Press <kbd>Ctrl K</kbd> to jump to a screen or an action.
            {demo ? " This window uses sample data." : ""}
          </p>
          <nav className="help-menu" aria-label="Help pages">
            {HELP_PAGES.map((entry) => (
              <button
                key={entry.key}
                type="button"
                className="help-menu__link"
                onClick={() => {
                  setOpen(false);
                  onOpenHelp(entry.key);
                }}
              >
                {entry.title}
              </button>
            ))}
          </nav>
          <div className="popover__foot">
            <Button
              variant="quiet"
              icon="search"
              onClick={() => {
                setOpen(false);
                onOpenPalette();
              }}
            >
              Jump to
            </Button>
            <Button variant="quiet" onClick={() => void reportProblem()}>
              Report a problem
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
