import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { PeopleData, PersonRow } from "../types";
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
  matchesStatus,
  shownStatus,
  statusCounts,
} from "../peopleStatus";
import { exportPeopleCsv } from "../data/client";
import { pickFile } from "../pick";
import { messages } from "../i18n";
import { joinCard } from "./mission/phase";

/**
 * The most tracks one person can edit. A rounds event gives one track per
 * editing round, so a stored cap above that list is not reachable.
 */
export function claimCapLimit(event: PeopleData["event"]): number {
  const rounds = event?.mode === "Classic" ? event.exchangeRounds : 0;
  return rounds > 0 ? Math.min(20, rounds) : 20;
}

/** The cap the roster shows: the stored cap, never above the editing rounds. */
export function shownClaimCap(
  row: Pick<PersonRow, "maxHandoffs">,
  event: PeopleData["event"],
): number {
  return Math.min(row.maxHandoffs, claimCapLimit(event));
}

export function PeopleView({
  data,
  onAction,
  onSetPaused,
  onSetClaimCap,
  onLeaveChange,
  onCarryFillIn,
  onAddAvailability,
  onRemoveAvailability,
  onAddFile,
  timezone,
}: {
  data: PeopleData;
  onAction: (label: string) => void;
  onSetPaused: (userId: string, paused: boolean) => void;
  /** MSW-237: raise one claim cap after a strict plan is refused. */
  onSetClaimCap?: (userId: string, claimCap: number) => Promise<void>;
  /** D-051: true marks the person as left; false asks them back. */
  onLeaveChange?: (userId: string, leave: boolean) => Promise<void> | void;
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
  timezone?: string;
}) {
  const [rows, setRows] = useState<PersonRow[]>(data.rows);
  const [query, setQuery] = useState("");
  const [role, setRole] = useState("all");
  const [status, setStatus] = useState("all");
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
    const rows = data.rows;
    const person = new URLSearchParams(window.location.search).get("person");
    let row =
      dialog === "restore"
        ? (rows.find((entry) => entry.status === "Left") ?? rows[0])
        : (rows.find((entry) => entry.status !== "Left") ?? rows[0]);
    if (dialog === "leave" && person === "fillin") {
      row =
        rows.find(
          (entry) => entry.role === "Fill-in" && entry.status !== "Left",
        ) ?? row;
    }
    return row ? { row, leave: dialog === "leave", step: 1 } : null;
  });
  const [awayFor, setAwayFor] = useState<PersonRow | null>(() =>
    new URLSearchParams(window.location.search).get("dialog") === "away"
      ? (data.rows[0] ?? null)
      : null,
  );
  const [awayStart, setAwayStart] = useState(() =>
    formatZonedField(nowSecs() + 86_400, timezone),
  );
  const [awayEnd, setAwayEnd] = useState(() =>
    formatZonedField(nowSecs() + 2 * 86_400, timezone),
  );
  const [awayNote, setAwayNote] = useState("");
  const [awayError, setAwayError] = useState<string | null>(null);
  const [claimFor, setClaimFor] = useState<PersonRow | null>(() =>
    new URLSearchParams(window.location.search).get("dialog") === "claim"
      ? (data.rows[0] ?? null)
      : null,
  );
  const [claimValue, setClaimValue] = useState(() =>
    new URLSearchParams(window.location.search).get("dialog") === "claim" &&
    data.rows[0]
      ? String(shownClaimCap(data.rows[0], data.event))
      : "",
  );
  const [claimError, setClaimError] = useState<string | null>(null);
  const capLimit = claimCapLimit(data.event);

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
        [
          row.displayName,
          row.id,
          row.seedTrack ?? "",
          row.timezone,
          row.deliveryRisk ? "delivery risk" : "",
        ]
          .join(" ")
          .toLowerCase()
          .includes(needle);
      const matchesRole = role === "all" || row.role === role;
      const matchesShownStatus = matchesStatus(row, status);
      return matchesQuery && matchesRole && matchesShownStatus;
    });
  }, [query, role, rows, status]);

  // Every number comes from the same derived status the row shows.
  const counts = statusCounts(rows);
  const fillIns = counts.fillIns;
  const risk = rows.filter((row) => row.deliveryRisk).length;
  const riskRow = rows.find((row) => row.deliveryRisk);
  const awayStartAt = zonedEpoch(awayStart, timezone);
  const awayEndAt = zonedEpoch(awayEnd, timezone);
  const awayValid =
    Number.isFinite(awayStartAt) &&
    Number.isFinite(awayEndAt) &&
    awayStartAt < awayEndAt;

  function openAway(row: PersonRow) {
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

  function togglePause(row: PersonRow) {
    setMenuFor(null);
    setRows((current) =>
      current.map((person) =>
        person.id === row.id
          ? {
              ...person,
              status: person.status === "Paused" ? "Ready" : "Paused",
              expiryStrikes:
                person.status === "Paused" ? 0 : person.expiryStrikes,
              cooldownUntil:
                person.status === "Paused" ? null : person.cooldownUntil,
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

  return (
    <div className="view">
      <PageHeader
        title="Participants"
        description={
          data.event.openSchedule
            ? "Open schedule is on. Participants also see the full mapping."
            : messages.privacy
        }
        actions={
          <Button
            variant="secondary"
            icon="download"
            onClick={() => exportPeopleCsv(rows, timezone, capLimit)}
            disabled={rows.length === 0}
          >
            Export CSV
          </Button>
        }
      />

      {data.event.openSchedule ? (
        <div className="banner banner--warn" role="status">
          <Icon name="eye-off" size={20} />
          <div>
            <strong>Open schedule is on.</strong> Participants also see the full
            matrix, seed owners, group names, editor names, titles, and comments.
          </div>
        </div>
      ) : null}

      <p className="field-help" aria-label="Participant totals">
        {[
          `${counts.active} active`,
          counts.ready > 0 && counts.ready !== counts.active
            ? `${counts.ready} ready`
            : null,
          counts.late > 0 ? `${counts.late} late` : null,
          counts.editing > 0 ? `${counts.editing} editing` : null,
          counts.expired > 0
            ? `${counts.expired} ${
                counts.expired === 1 ? "offer expired" : "offers expired"
              }`
            : null,
          counts.paused > 0 ? `${counts.paused} paused` : null,
          fillIns > 0
            ? `${fillIns} ${fillIns === 1 ? "fill-in" : "fill-ins"}, counted in the statuses above`
            : null,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      <p
        className="field-help status-legend"
        role="note"
        aria-label="Status legend"
      >
        <strong>Ready</strong>: no track held now. <strong>Editing</strong>: a
        track is due now. <strong>Late</strong>: a track is past its due time.{" "}
        <strong>Active</strong>: everyone who has not left or been removed.
      </p>
      {counts.gone > 0 ? (
        <p className="field-help">
          {counts.gone} {counts.gone === 1 ? "person is" : "people are"} left or
          removed. They stay in the table with no actions.
        </p>
      ) : null}

      {risk > 0 ? (
        <p className="banner banner--warn">
          <Icon name="alert" size={16} />
          {riskRow?.displayName ?? "One participant"} did not get the join DM.
          Review the private thread setting.
          <button
            type="button"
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
            className="input input--search"
            placeholder="Search a person, track, or timezone"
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
            rows.length === 0
              ? "Nobody has seeded a track yet"
              : "No people match this filter"
          }
          detail={
            rows.length === 0
              ? data.event && joinCard(data.event).open
                ? "Joining is open. Share the join instructions. A person without a seed becomes a fill-in when the roster locks."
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
                }}
              >
                Clear filters
              </Button>
            ) : undefined
          }
        />
      ) : (
        <div
          className={`table-card people-table-card ${
            filtered.length > 16 ? "table-card--bounded" : ""
          }`}
          tabIndex={filtered.length > 16 ? 0 : undefined}
          aria-label={
            filtered.length > 16
              ? "Participant table, scroll for more rows"
              : undefined
          }
        >
          <table className="people-table">
            <caption className="visually-hidden">
              Participants, status, seed track, timezone, tracks, join date,
              and actions
            </caption>
            <thead>
              <tr>
                <th scope="col">Person</th>
                <th scope="col">Status</th>
                <th scope="col">Seed track</th>
                <th scope="col" className="col-timezone">
                  Timezone
                </th>
                <th scope="col" className="col-tracks">
                  Tracks / claim cap
                </th>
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
                              <span className="visually-hidden">
                                Message failure
                              </span>
                            </span>
                          ) : null}
                        </span>
                        {row.away.length > 0 ? (
                          <small className="person-meta person-away">
                            <Icon name="calendar" size={13} /> Away{" "}
                            {formatAwayShort(
                              row.away[0].startsAt,
                              row.away[0].endsAt,
                              timezone,
                            )}
                            {row.away.length > 1
                              ? ` +${row.away.length - 1}`
                              : ""}
                          </small>
                        ) : null}
                      </span>
                    </span>
                  </td>
                  <td>
                    <span className="cell-label">Status</span>
                    <StatusChip
                      plain
                      tone={
                        shownStatus(row) === "Ready"
                          ? "ok"
                          : shownStatus(row) === "Editing"
                            ? "info"
                            : row.status === "Left" || row.status === "Removed"
                            ? "muted"
                            : "warn"
                      }
                    >
                      {shownStatus(row)}
                    </StatusChip>
                    {row.expiryStrikes > 0 ? (
                      <small className="muted person-expiry">
                        {row.expiryStrikes}{" "}
                        {row.expiryStrikes === 1
                          ? "expired offer"
                          : "expired offers"}
                        {row.cooldownUntil
                          ? ` · cooldown until ${formatInstant(
                              row.cooldownUntil,
                              timezone,
                            )}`
                          : ""}
                      </small>
                    ) : null}
                  </td>
                  <td>
                    <span className="cell-label">Seed track</span>
                    {row.seedTrack ? (
                      <code className="track-code">{row.seedTrack}</code>
                    ) : (
                      <span className="muted">No personal track</span>
                    )}
                  </td>
                  <td className="col-timezone">
                    <span className="cell-label">Timezone</span>
                    {row.timezone}
                  </td>
                  <td className="col-tracks">
                    <span className="cell-label">Tracks / claim cap</span>
                    <span className="handoff-count">
                      {row.handoffsUsed} of {shownClaimCap(row, data.event)}
                    </span>
                  </td>
                  <td className="col-joined">
                    <span className="cell-label">Joined</span>
                    <time>{formatDate(row.joinedAt, timezone)}</time>
                  </td>
                  <td className="col-action">
                    <RowActions
                      row={row}
                      open={menuFor === row.id}
                      onToggle={() =>
                        setMenuFor(menuFor === row.id ? null : row.id)
                      }
                      onAway={() => openAway(row)}
                      onClaimCap={() => openClaim(row)}
                      canSetClaimCap={Boolean(onSetClaimCap)}
                      onPause={() => togglePause(row)}
                      onLeave={() => setLeaveFor({ row, leave: true, step: 1 })}
                      onRestore={() => setLeaveFor({ row, leave: false, step: 1 })}
                      onCopied={setCopyNote}
                      onAddFile={() => void addFile(row)}
                    />
                    {fileError?.id === row.id ? (
                      <small className="row-error" role="alert">
                        {fileError.text}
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

      {leaveFor ? (
        <Dialog
          title={
            leaveFor.leave
              ? `Mark ${leaveFor.row.displayName} as left`
              : `Restore ${leaveFor.row.displayName}`
          }
          onClose={() => setLeaveFor(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setLeaveFor(null)}>
                Cancel
              </Button>
              {leaveFor.step === 1 ? (
                <Button
                  variant={leaveFor.leave ? "danger" : "primary"}
                  className={leaveFor.leave ? "dialog__danger-action" : undefined}
                  onClick={() => setLeaveFor({ ...leaveFor, step: 2 })}
                >
                  {leaveFor.leave ? "Mark as left" : "Continue"}
                </Button>
              ) : (
                <Button
                  variant={leaveFor.leave ? "danger" : "primary"}
                  className={leaveFor.leave ? "dialog__danger-action" : undefined}
                  onClick={async () => {
                    await onLeaveChange?.(leaveFor.row.id, leaveFor.leave);
                    const holding = leaveFor.row.holding;
                    const carry = leaveFor.leave && holding ? holding : null;
                    setLeaveFor(null);
                    if (carry) {
                      onCarryFillIn?.({
                        trackCode: carry.trackCode,
                        roundNo: carry.roundNo,
                        holderName: leaveFor.row.displayName,
                        holderState: "left the event",
                        deadlineAt:
                          data.event?.round === carry.roundNo
                            ? (data.event.roundDeadlineAt ?? null)
                            : null,
                      });
                    }
                  }}
                >
                  {leaveFor.leave
                    ? leaveFor.row.holding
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
                    matter, so the host sees which gap the leave opens. */}
                {leaveFor.row.holding ? (
                  <>
                    <li>
                      Before: {leaveFor.row.displayName} holds track{" "}
                      {leaveFor.row.holding.trackCode} in Round{" "}
                      {leaveFor.row.holding.roundNo}.
                    </li>
                    <li>
                      {data.event?.mode === "Async"
                        ? `After: track ${leaveFor.row.holding.trackCode} goes back to the queue unchanged.`
                        : `After: track ${leaveFor.row.holding.trackCode} has no holder in Round ${leaveFor.row.holding.roundNo}. You choose who takes the track.`}
                    </li>
                  </>
                ) : (
                  <li>
                    {leaveFor.row.displayName} holds no track now. No round gets
                    a gap from this change.
                  </li>
                )}
                <li>
                  Tracks / claim cap: {leaveFor.row.handoffsUsed} /{" "}
                  {shownClaimCap(leaveFor.row, data.event)}.
                </li>
                {leaveFor.row.role === "Participant" ? (
                  <li>
                    This person&apos;s seed track stays in the event and keeps
                    circulating.
                  </li>
                ) : (
                  <li>This person has no personal seed track.</li>
                )}
                <li>Past credits keep the name.</li>
                <li>You can ask them to return; they must accept.</li>
              </ul>
            ) : (
              <p>
                The bot sends one DM with Confirm and Decline.{" "}
                {data.event?.mode === "Async"
                  ? "Only a confirm returns the person to the queue. Offers resume at the next wave. A skipped turn stays skipped."
                  : "Only a confirm returns the person, with planned turns from the next round that opens. A skipped turn stays skipped."}{" "}
                The invitation expires after 7 days.
              </p>
            )
          ) : (
            <p>
              {leaveFor.leave
                ? leaveFor.row.holding
                  ? `Mark ${leaveFor.row.displayName} as left now? Track ${leaveFor.row.holding.trackCode} then has no holder in Round ${leaveFor.row.holding.roundNo}. The chooser opens for that track.`
                  : `Mark ${leaveFor.row.displayName} as left now? The audit log records this.`
                : `Send the restore DM to ${leaveFor.row.displayName} now? The audit log records this.`}
            </p>
          )}
        </Dialog>
      ) : null}

      {awayFor ? (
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
                    setAwayError("Away until must be after Away from.");
                    document.getElementById("away-start")?.focus();
                    return;
                  }
                  setAwayError(null);
                  onAddAvailability(
                    awayFor.id,
                    awayStartAt,
                    awayEndAt,
                    awayNote.trim(),
                  );
                  setAwayFor(null);
                }}
              >
                Add away dates
              </Button>
            </>
          }
        >
          {data.event?.mode === "Async" ? (
            <p>
              This event sends offers in waves, so an away range does not
              change a plan. Use Pause to stop this person&apos;s offers until
              they are ready again.
            </p>
          ) : strictAway ? (
            <p className="dialog__warning">
              This blocks the whole schedule until the dates are removed:
              everyone edits every round in this event.
            </p>
          ) : (
            <p>
              The planner skips this person in the rounds that overlap the away
              dates. Each empty round needs someone to take it, or a manual edit.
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
            help="The first time they can work again. It must be after Away from."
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
          title={`Claim cap for ${claimFor.displayName}`}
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
                  Number(claimValue) < 1 ||
                  Number(claimValue) > capLimit
                }
                onClick={async () => {
                  const count = Number(claimValue);
                  if (!Number.isInteger(count) || count < 1 || count > capLimit) {
                    return;
                  }
                  setClaimError(null);
                  try {
                    await onSetClaimCap?.(claimFor.id, count);
                    setRows((current) =>
                      current.map((person) =>
                        person.id === claimFor.id
                          ? { ...person, maxHandoffs: count }
                          : person,
                      ),
                    );
                    setClaimFor(null);
                  } catch (error) {
                    setClaimError(
                      error instanceof Error
                        ? error.message
                        : "The claim cap was not changed.",
                    );
                  }
                }}
              >
                Set claim cap
              </Button>
            </>
          }
        >
          <p>
            {claimFor.displayName} currently edits {claimFor.handoffsUsed} of{" "}
            {shownClaimCap(claimFor, data.event)} tracks. Full coverage needs
            every editing round. A raise can make a strict plan possible.
          </p>
          <Field
            label="Claim cap"
            htmlFor="claim-cap"
            helpId="claim-cap-help"
            help={`The number of tracks this person edits. Enter 1 to ${capLimit}.`}
          >
            <input
              id="claim-cap"
              className="input"
              type="number"
              min={1}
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
    </div>
  );
}

function RowActions({
  row,
  open,
  onToggle,
  onAway,
  onClaimCap,
  canSetClaimCap,
  onPause,
  onLeave,
  onRestore,
  onCopied,
  onAddFile,
}: {
  row: PersonRow;
  open: boolean;
  onToggle: () => void;
  onAway: () => void;
  onClaimCap: () => void;
  canSetClaimCap: boolean;
  onPause: () => void;
  onLeave: () => void;
  onRestore: () => void;
  onCopied: (note: { ok: boolean; text: string }) => void;
  onAddFile: () => void;
}) {
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const [position, setPosition] = useState({ top: 0, left: 0 });

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    const trigger = triggerRef.current;
    const panel = panelRef.current;
    if (!trigger || !panel) {
      return;
    }
    // The panel sits below the trigger (or above it near the bottom edge),
    // never over it. Layout can still move after the menu opens, so place it
    // again on the next frame and on scroll or resize.
    function place() {
      const rect = trigger!.getBoundingClientRect();
      const width = panel!.offsetWidth || 176;
      const height = panel!.offsetHeight || 160;
      const left = Math.min(
        Math.max(8, rect.right - width),
        Math.max(8, window.innerWidth - width - 8),
      );
      const below = rect.bottom + 4;
      const top =
        below + height > window.innerHeight - 8
          ? Math.max(8, rect.top - height - 4)
          : below;
      setPosition({ top, left });
    }
    place();
    const frame = requestAnimationFrame(place);
    void document.fonts?.ready.then(place);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    panel.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true });
    // Menu keys: arrows and Home/End move, Escape and Tab close and return
    // focus to the trigger, and focus leaving the menu closes it.
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault();
        onToggle();
        return;
      }
      const options = [...panel!.querySelectorAll<HTMLButtonElement>("[role=menuitem]")];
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
        onToggle();
      }
    }
    document.addEventListener("keydown", onKey);
    panel.addEventListener("focusout", onFocusOut);
    return () => {
      document.removeEventListener("keydown", onKey);
      panel.removeEventListener("focusout", onFocusOut);
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      if (trigger.isConnected) {
        trigger.focus();
      }
    };
  }, [open, onToggle]);

  if (row.status === "Removed") {
    return <span className="muted">No action</span>;
  }

  // The host picks only the file: the person and the turn are known.
  const addFileItem = {
    label: "Add their file…",
    icon: "file" as const,
    run: onAddFile,
    disabled: !row.holding,
    hint: row.holding ? null : "No turn to add a file to",
  };
  type MenuItem = {
    label: string;
    icon: Parameters<typeof Icon>[0]["name"];
    run: () => void;
    disabled?: boolean;
    hint?: string | null;
  };
  const items: MenuItem[] | null =
    row.status === "Left"
      ? row.restorePending
        ? null
        : [
            { label: "Restore", icon: "users" as const, run: onRestore },
            { ...addFileItem, disabled: true, hint: "No turn to add a file to" },
          ]
      : [
          { label: "Away dates (auto-resume)", icon: "calendar" as const, run: onAway },
          ...(canSetClaimCap
            ? [
                {
                  label: "Change claim cap…",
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
          { label: "Mark as left…", icon: "minus" as const, run: onLeave },
          addFileItem,
          {
            label: "Copy Discord ID (for support)",
            icon: "copy" as const,
            run: () => {
              const failed = {
                ok: false,
                text: `Could not copy. ${row.displayName}'s Discord ID is ${row.id}.`,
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
        onClick={onToggle}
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
              {items.map((item) => (
                <button
                  key={item.label}
                  type="button"
                  role="menuitem"
                  disabled={item.disabled || undefined}
                  title={item.hint ?? undefined}
                  aria-description={item.hint ?? undefined}
                  onClick={() => {
                    onToggle();
                    item.run();
                  }}
                >
                  <Icon name={item.icon} size={15} /> {item.label}
                  {item.hint ? (
                    <span className="row-menu__hint">{item.hint}</span>
                  ) : null}
                </button>
              ))}
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

function formatAwayShort(
  startsAt: number,
  endsAt: number,
  timezone?: string,
) {
  return `${formatDay(startsAt, timezone)}–${formatDay(endsAt, timezone)}`;
}

function formatAwayRange(
  startsAt: number,
  endsAt: number,
  timezone?: string,
) {
  return `${formatInstant(startsAt, timezone)} to ${formatInstant(
    endsAt,
    timezone,
  )}`;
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
