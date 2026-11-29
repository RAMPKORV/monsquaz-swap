import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { PeopleData, PersonRow } from "../types";
import {
  Button,
  Dialog,
  EmptyState,
  Field,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { Icon } from "../icons";
import { pickFile } from "../pick";
import {
  formatDate,
  formatDay,
  formatInstant,
  nowSecs,
  parseZonedInput,
  toZonedInput,
} from "../format";

export function PeopleView({
  data,
  onAction,
  onSetPaused,
  onLeaveChange,
  onAddAvailability,
  onRemoveAvailability,
  onAddFile,
  timezone,
}: {
  data: PeopleData;
  onAction: (label: string) => void;
  onSetPaused: (userId: string, paused: boolean) => void;
  /** D-051: true marks the person as left; false asks them back. */
  onLeaveChange?: (userId: string, leave: boolean) => void;
  onAddAvailability: (
    participantId: string,
    startsAt: number,
    endsAt: number,
    note: string,
  ) => void;
  onRemoveAvailability: (id: string) => void;
  /** MSW-201: add a file for a person who cannot send it. */
  onAddFile: (participantId: string, path: string) => Promise<void>;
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
    toZonedInput(nowSecs() + 86_400, timezone),
  );
  const [awayEnd, setAwayEnd] = useState(() =>
    toZonedInput(nowSecs() + 2 * 86_400, timezone),
  );
  const [awayNote, setAwayNote] = useState("");
  const [awayError, setAwayError] = useState<string | null>(null);
  const [fileError, setFileError] = useState<{
    id: string;
    text: string;
  } | null>(null);

  useEffect(() => {
    setRows(data.rows);
  }, [data]);

  useEffect(() => {
    if (!menuFor) {
      return;
    }
    function close(event: PointerEvent) {
      const target = event.target as HTMLElement | null;
      if (!target?.closest(".row-menu")) {
        setMenuFor(null);
      }
    }
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [menuFor]);

  async function addFile(row: PersonRow) {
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
      const matchesStatus = status === "all" || row.status === status;
      return matchesQuery && matchesRole && matchesStatus;
    });
  }, [query, role, rows, status]);

  // Every tile comes from the same rows. Ready + Paused = Active. Fill-ins are
  // a role, not a status, and the label says so.
  const active = rows.filter(
    (row) => row.status === "Ready" || row.status === "Paused",
  ).length;
  const ready = rows.filter((row) => row.status === "Ready").length;
  const paused = rows.filter((row) => row.status === "Paused").length;
  const fillIns = rows.filter((row) => row.role === "Fill-in").length;
  const gone = rows.filter(
    (row) => row.status === "Left" || row.status === "Removed",
  ).length;
  const risk = rows.filter((row) => row.deliveryRisk).length;
  const riskRow = rows.find((row) => row.deliveryRisk);
  const awayStartAt = parseZonedInput(awayStart, timezone);
  const awayEndAt = parseZonedInput(awayEnd, timezone);
  const awayValid =
    Number.isFinite(awayStartAt) &&
    Number.isFinite(awayEndAt) &&
    awayStartAt < awayEndAt;

  function openAway(row: PersonRow) {
    setMenuFor(null);
    setAwayFor(row);
    setAwayStart(toZonedInput(nowSecs() + 86_400, timezone));
    setAwayEnd(toZonedInput(nowSecs() + 2 * 86_400, timezone));
    setAwayNote("");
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

  if (!data.event) {
    return (
      <div className="view">
        <PageHeader
          title="Participants"
          description="Each participant owns one anonymous track. Fill-ins join without a personal track."
        />
        <EmptyState
          icon="users"
          title="No event yet"
          detail="Create an event first. People then join by sending one seed track to the bot."
          action={
            <Button variant="secondary" onClick={() => onAction("Open event setup")}>
              Open event setup
            </Button>
          }
        />
      </div>
    );
  }

  return (
    <div className="view">
      <PageHeader
        title="Participants"
        description={`${data.event.name}. ${
          data.event.openSchedule
            ? "Open schedule is on. Participants also see the full mapping."
            : "The host sees the mapping; participants do not."
        }`}
        actions={
          <StatusChip tone={paused > 0 ? "warn" : "ok"}>
            {paused > 0 ? `${paused} paused` : "All ready"}
          </StatusChip>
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

      <div className="people-summary" aria-label="Participant totals">
        <Fact label="Active" value={active} icon="users" />
        <Fact label="Ready" value={ready} icon="check" />
        <Fact
          label="Paused"
          value={paused}
          icon="pause"
          tone={paused > 0 ? "warn" : "ok"}
        />
        <Fact label="Fill-ins" value={fillIns} icon="shuffle" />
      </div>
      {gone > 0 ? (
        <p className="field-help">
          {gone} {gone === 1 ? "person is" : "people are"} left or removed. They
          stay in the table with no actions.
        </p>
      ) : null}

      {risk > 0 ? (
        <p className="banner banner--warn">
          <Icon name="alert" size={16} />
          {riskRow?.displayName ?? "One participant"} did not get the join DM.
          Review the fallback in settings.
          <button
            type="button"
            className="link-button"
            onClick={() => onAction("Open settings")}
          >
            Open settings
          </button>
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
            <option value="Ready">Ready</option>
            <option value="Paused">Paused</option>
            <option value="Left">Left</option>
            <option value="Removed">Removed</option>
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
              ? "The doors are open. Share the join instructions. A signup without a seed becomes a fill-in when signups close."
              : "Clear the search or choose another role or status."
          }
          action={
            rows.length > 0 ? (
              <Button
                variant="secondary"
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
              Participants, role, status, seed track, timezone, handoffs, join
              date, and actions
            </caption>
            <thead>
              <tr>
                <th scope="col">Person</th>
                <th scope="col">Role</th>
                <th scope="col">Status</th>
                <th scope="col">Seed track</th>
                <th scope="col" className="col-timezone">
                  Timezone
                </th>
                <th scope="col" className="col-handoffs">
                  Handoffs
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
                    <span className="cell-label">Role</span>
                    <span
                      className={`role role--${
                        row.role === "Fill-in" ? "fill" : "seed"
                      }`}
                    >
                      {row.role}
                    </span>
                  </td>
                  <td>
                    <span className="cell-label">Status</span>
                    <StatusChip
                      plain
                      tone={
                        row.status === "Ready"
                          ? "ok"
                          : row.status === "Paused"
                            ? "warn"
                            : "muted"
                      }
                    >
                      {row.status}
                    </StatusChip>
                    {row.turn?.lateAddedByHost ? (
                      <small className="muted person-expiry">
                        Late file added by host
                      </small>
                    ) : null}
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
                  <td className="col-handoffs">
                    <span className="cell-label">Handoffs</span>
                    <span className="handoff-count">
                      <strong>{row.handoffsUsed}</strong> / {row.maxHandoffs}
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
                      onPause={() => togglePause(row)}
                      onLeave={() => setLeaveFor({ row, leave: true, step: 1 })}
                      onRestore={() => setLeaveFor({ row, leave: false, step: 1 })}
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
                  variant="primary"
                  onClick={() => setLeaveFor({ ...leaveFor, step: 2 })}
                >
                  Continue
                </Button>
              ) : (
                <Button
                  variant={leaveFor.leave ? "danger" : "primary"}
                  onClick={() => {
                    onLeaveChange?.(leaveFor.row.id, leaveFor.leave);
                    setLeaveFor(null);
                  }}
                >
                  {leaveFor.leave ? "Mark as left now" : "Send the restore DM"}
                </Button>
              )}
            </>
          }
        >
          {leaveFor.step === 1 ? (
            leaveFor.leave ? (
              <ul className="dialog-list">
                <li>A held track is skipped now and returns unchanged.</li>
                {leaveFor.row.role === "Participant" ? (
                  <li>
                    This person&apos;s seed track stays in the event and keeps
                    circulating.
                  </li>
                ) : (
                  <li>This person has no personal seed track.</li>
                )}
                <li>Past credits keep the name.</li>
                <li>
                  The bot sends this person no DMs unless you ask them to
                  return.
                </li>
                <li>Only you can undo this, and the person must confirm.</li>
              </ul>
            ) : (
              <p>
                The bot sends one DM with Confirm and Decline. Only a confirm
                returns the person, with planned turns from the next round that
                opens. A skipped turn stays skipped. The invitation expires
                after 7 days.
              </p>
            )
          ) : (
            <p>
              {leaveFor.leave
                ? `Mark ${leaveFor.row.displayName} as left now? The audit log records this.`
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
              <Button variant="quiet" onClick={() => setAwayFor(null)}>
                Keep the schedule
              </Button>
              <Button
                variant="primary"
                disabled={!awayValid}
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
                Add away range
              </Button>
            </>
          }
        >
          <p>
            {data.event?.handoffPolicy === "Strict"
              ? "Full coverage cannot skip a round. This range removes the participant from each exchange round that overlaps it, so the schedule is blocked until you remove the range or switch Participation to Cap-limited."
              : "The planner skips this person in the exchange rounds that overlap an away range. Each empty round needs a fill-in or a manual edit. The seed round is not affected."}{" "}
            Times use the event timezone. The database stores UTC.
          </p>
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
                    ariaLabel={`Remove away range for ${awayFor.displayName}`}
                    onClick={() => onRemoveAvailability(range.id)}
                  >
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          {awayError ? (
            <p className="field-help field-help--danger" role="alert">
              {awayError}
            </p>
          ) : null}
          <Field
            label="Away from"
            htmlFor="away-start"
            helpId="away-start-help"
            help="The time uses the event timezone. The range ends at the first available time."
          >
            <input
              id="away-start"
              className="input"
              type="datetime-local"
              aria-describedby="away-start-help"
              aria-invalid={awayError ? true : undefined}
              value={awayStart}
              onChange={(event) => setAwayStart(event.target.value)}
            />
          </Field>
          <Field
            label="Away until"
            htmlFor="away-end"
            helpId="away-end-help"
            help="Away until must be after Away from."
          >
            <input
              id="away-end"
              className="input"
              type="datetime-local"
              aria-describedby="away-end-help"
              aria-invalid={awayError ? true : undefined}
              value={awayEnd}
              onChange={(event) => setAwayEnd(event.target.value)}
            />
          </Field>
          <Field label="Note" htmlFor="away-note">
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
    </div>
  );
}

function RowActions({
  row,
  open,
  onToggle,
  onAway,
  onPause,
  onLeave,
  onRestore,
  onAddFile,
}: {
  row: PersonRow;
  open: boolean;
  onToggle: () => void;
  onAway: () => void;
  onPause: () => void;
  onLeave: () => void;
  onRestore: () => void;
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
    const rect = trigger.getBoundingClientRect();
    const width = panel.offsetWidth || 176;
    const height = panel.offsetHeight || 160;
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
    panel.querySelector<HTMLButtonElement>("button")?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onToggle();
      }
    }
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      if (trigger.isConnected) {
        trigger.focus();
      }
    };
  }, [open, onToggle]);

  if (row.status === "Removed") {
    return <span className="muted">No action</span>;
  }

  // D-077: the turn and the deadline are known, so the host picks only the
  // file. A person with no held turn gets the reason in the item.
  const addFileItem = {
    label: "Add their file…",
    icon: "file" as const,
    run: onAddFile,
    disabled: !row.turn,
    hint: row.turn ? null : "No turn to add a file to",
  };
  const items =
    row.status === "Left"
      ? row.restorePending
        ? null
        : [
            { label: "Restore", icon: "users" as const, run: onRestore },
            { ...addFileItem, disabled: true, hint: "No turn to add a file to" },
          ]
      : [
          { label: "Away dates", icon: "calendar" as const, run: onAway },
          {
            label: row.status === "Paused" ? "Resume" : "Pause",
            icon: row.status === "Paused" ? ("play" as const) : ("pause" as const),
            run: onPause,
          },
          { label: "Mark as left", icon: "minus" as const, run: onLeave },
          addFileItem,
          {
            label: "Copy user ID",
            icon: "copy" as const,
            run: () => {
              void navigator.clipboard?.writeText(row.id);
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
              style={{ position: "fixed", top: position.top, left: position.left }}
            >
              {items.map((item) => (
                <button
                  key={item.label}
                  type="button"
                  role="menuitem"
                  disabled={"disabled" in item && item.disabled}
                  onClick={() => {
                    onToggle();
                    item.run();
                  }}
                >
                  <Icon name={item.icon} size={15} /> {item.label}
                  {"hint" in item && item.hint ? (
                    <small className="row-menu__hint">{item.hint}</small>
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

function Fact({
  label,
  value,
  icon,
  tone = "ok",
}: {
  label: string;
  value: number;
  icon: "users" | "shuffle" | "alert" | "check" | "pause";
  tone?: "ok" | "warn";
}) {
  return (
    <div className={`fact ${tone === "warn" ? "fact--warn" : ""}`}>
      <Icon name={icon} size={18} />
      <span>
        <strong>{value}</strong>
        <small>{label}</small>
      </span>
    </div>
  );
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
      <div className="people-summary">
        {Array.from({ length: 4 }, (_, index) => (
          <Skeleton key={index} width="100%" height={76} />
        ))}
      </div>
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
