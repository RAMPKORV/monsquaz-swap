import { useEffect, useMemo, useRef, useState } from "react";
import type { AuditEntry } from "../types";
import { Button, Dialog, EmptyState, NoEventState, PageHeader, Skeleton } from "../components";
import { Icon } from "../icons";
import { roundWords } from "../format";
import { maskPeople, useTrackNames, type TrackNames } from "../trackNames";

/**
 * D-113 / R2 M3: with Hide names on, the log shows no seed owner, no person,
 * and no track code. Each seed reads "a track" and each person "a person".
 */
function maskEntry(names: TrackNames, entry: AuditEntry): AuditEntry {
  if (!names.hidden) {
    return entry;
  }
  const mask = (text: string) => maskPeople(names, entry.people, text);
  return {
    ...entry,
    actor: mask(entry.actor),
    subject: mask(entry.subject),
    reason: mask(entry.reason),
    changes: entry.changes.map((change) => ({
      ...change,
      before: mask(change.before),
      after: mask(change.after),
    })),
    details: entry.details
      .filter((detail) => detail.label !== "Track code")
      .map((detail) => ({ ...detail, value: mask(detail.value) })),
  };
}

/** D-123: one filter covers both Step in actions. */
const actionGroups: Record<string, string> = {
  "Stepped in": "Step in",
  "Step in undone": "Step in",
};

/** The filter option that an audit action falls under. */
export function actionFilter(action: string): string {
  return actionGroups[action] ?? action;
}

export function AuditLogView({
  entries: stored,
  total = stored.length,
  query: controlledQuery,
  onQueryChange,
  onSearch,
  searching = false,
  hasEvent,
  timezone,
  onExport,
  onNavigate,
}: {
  entries: AuditEntry[];
  /** The true number of entries, or of matches while a search runs. */
  total?: number;
  /** The host searches the full log on the server, not this page. */
  query?: string;
  onQueryChange?: (query: string) => void;
  onSearch?: (query: string) => void;
  searching?: boolean;
  hasEvent: boolean;
  timezone: string;
  onExport: () => void;
  onNavigate: () => void;
}) {
  const names = useTrackNames();
  const entries = useMemo(() => stored.map((entry) => maskEntry(names, entry)), [names, stored]);
  const [ownQuery, setOwnQuery] = useState("");
  const query = controlledQuery ?? ownQuery;
  const setQuery = (value: string) => {
    if (controlledQuery === undefined) {
      setOwnQuery(value);
    }
    onQueryChange?.(value);
  };
  const [action, setAction] = useState("all");
  const [openEntry, setOpenEntry] = useState<AuditEntry | null>(null);
  // One tab stop for the whole list. Arrow Up and Down move between rows, so
  // 5,000 entries are not 5,000 tab stops (MSW-300).
  const [focusedRow, setFocusedRow] = useState(0);
  // Start a server search only after the host stops typing. The ref keeps a
  // parent re-render from cancelling the pending timer.
  const onSearchRef = useRef(onSearch);
  useEffect(() => {
    onSearchRef.current = onSearch;
  }, [onSearch]);
  const searchedQuery = useRef(query);
  useEffect(() => {
    if (!onSearchRef.current || searchedQuery.current === query) {
      return;
    }
    searchedQuery.current = query;
    const timer = window.setTimeout(() => onSearchRef.current?.(query), 300);
    return () => window.clearTimeout(timer);
  }, [query]);

  const ordered = useMemo(
    () => [...entries].sort((left, right) => (right.atSeconds ?? 0) - (left.atSeconds ?? 0)),
    [entries],
  );

  const actions = useMemo(
    () => Array.from(new Set(ordered.map((entry) => actionFilter(entry.action)))).sort(),
    [ordered],
  );

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return ordered.filter((entry) => {
      const matchesAction = action === "all" || actionFilter(entry.action) === action;
      const matchesQuery =
        needle.length === 0 ||
        [entry.actor, entry.action, roundWords(entry.subject), roundWords(entry.reason), entry.code]
          .join(" ")
          .toLowerCase()
          .includes(needle);
      return matchesAction && matchesQuery;
    });
  }, [action, ordered, query]);

  // A search with no match is not an empty log: keep the bar and the export.
  const hasQuery = query.trim().length > 0;
  const exportDisabled = entries.length === 0 && !hasQuery;
  const exportReason = hasEvent
    ? "No entries are recorded yet."
    : "There is no event yet. Nothing is recorded.";

  return (
    <div className="view">
      <PageHeader
        title="Audit log"
        description={
          entries.length === 0
            ? ""
            : `Host actions and transitions. Only you can see this log. The CSV export contains participant names and track codes. Event timezone: ${timezone}. Entries cannot be edited or deleted.`
        }
        actions={
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            onClick={onExport}
            disabled={exportDisabled}
            describedBy={exportDisabled ? "audit-export-help" : undefined}
          >
            Export CSV
          </Button>
        }
      />

      {/* The empty state says the fact once; this keeps the reason on the
          disabled control without printing it a second time (MSW-263). */}
      {exportDisabled ? (
        <span className="visually-hidden" id="audit-export-help">
          {exportReason}
        </span>
      ) : null}

      {entries.length === 0 && !hasQuery ? (
        hasEvent ? (
          <EmptyState
            icon="audit"
            title="No audit entries yet"
            detail="Host actions and event transitions appear here. Nothing is hidden from the host."
            action={
              <Button variant="primary" onClick={onNavigate}>
                Open mission control
              </Button>
            }
          />
        ) : (
          <NoEventState onOpenSetup={onNavigate} />
        )
      ) : (
        <>
          <section className="filter-bar" aria-label="Audit filters">
            <div className="search">
              <Icon name="search" size={18} />
              <label className="visually-hidden" htmlFor="audit-search">
                Search the audit log
              </label>
              <input
                id="audit-search"
                data-read-only-allowed="true"
                className="input input--search"
                placeholder="Search actor, track, reason, or code"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>
            <div className="select-wrap">
              <label className="visually-hidden" htmlFor="audit-action">
                Filter by action
              </label>
              <select
                id="audit-action"
                data-read-only-allowed="true"
                className="input"
                value={action}
                onChange={(event) => setAction(event.target.value)}
              >
                <option value="all">All actions</option>
                {actions.map((value) => (
                  <option value={value} key={value}>
                    {value}
                  </option>
                ))}
              </select>
            </div>
            <p className="filter-count" role="status">
              {filtered.length} of {total} entries
              {total > entries.length ? ` · loaded ${entries.length}` : ""}
              {searching && query.trim() ? " · searching the full log…" : ""}
            </p>
          </section>

          {filtered.length === 0 ? (
            <EmptyState
              icon="audit"
              title="No entries match this filter"
              detail="Clear the search or choose another action. The full log is still here."
              action={
                <Button
                  variant="primary"
                  readOnlyAllowed
                  onClick={() => {
                    setQuery("");
                    setAction("all");
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <div
              className={`table-card ${filtered.length > 16 ? "table-card--bounded" : ""}`}
              tabIndex={filtered.length > 16 ? 0 : undefined}
              aria-label={filtered.length > 16 ? "Audit log, scroll for more entries" : undefined}
            >
              <table className="audit-table">
                <caption className="visually-hidden">Audit log entries, newest first</caption>
                <thead>
                  <tr>
                    <th scope="col">Time</th>
                    <th scope="col">Actor</th>
                    <th scope="col">Action</th>
                    <th scope="col">Subject</th>
                    <th scope="col" className="col-reason">
                      Reason
                    </th>
                    <th scope="col" className="col-code">
                      Code
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {filtered.map((entry, index) => (
                    <tr
                      key={entry.id}
                      className="audit-row"
                      data-row={index}
                      tabIndex={index === Math.min(focusedRow, filtered.length - 1) ? 0 : -1}
                      aria-haspopup="dialog"
                      aria-expanded={openEntry?.id === entry.id}
                      onFocus={() => setFocusedRow(index)}
                      onClick={() => setOpenEntry(entry)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter" || event.key === " ") {
                          event.preventDefault();
                          setOpenEntry(entry);
                        }
                        const step =
                          event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
                        if (step === 0) {
                          return;
                        }
                        const next = Math.min(Math.max(index + step, 0), filtered.length - 1);
                        if (next === index) {
                          return;
                        }
                        event.preventDefault();
                        setFocusedRow(next);
                        document
                          .querySelector<HTMLElement>(`.audit-row[data-row="${next}"]`)
                          ?.focus();
                      }}
                    >
                      <td className="cell-time">
                        <span className="cell-label">Time</span>
                        <time>{entry.at}</time>
                      </td>
                      <td>
                        <span className="cell-label">Actor</span>
                        <span
                          className={
                            entry.actor === "Host"
                              ? "actor actor--host"
                              : entry.actor === "Bot"
                                ? "actor actor--bot"
                                : "actor"
                          }
                        >
                          {entry.actor}
                        </span>
                      </td>
                      <td>
                        <span className="cell-label">Action</span>
                        <code className="action-code">{entry.action}</code>
                      </td>
                      <td className={entry.subject ? undefined : "cell-empty"}>
                        {entry.subject ? (
                          <>
                            <span className="cell-label">Subject</span>
                            <span className="cell-subject">{roundWords(entry.subject)}</span>
                          </>
                        ) : null}
                      </td>
                      <td
                        className={
                          entry.reason
                            ? "col-reason cell-reason"
                            : "col-reason cell-reason cell-empty"
                        }
                      >
                        {entry.reason ? (
                          <>
                            <span className="cell-label">Reason</span>
                            {roundWords(entry.reason)}
                          </>
                        ) : null}
                      </td>
                      <td className="col-code">
                        <span className="cell-label">Code</span>
                        <code className="mono-muted">{entry.code}</code>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {filtered.length > 16 ? (
            <p className="table-scroll-cue" aria-hidden="true">
              Scroll the table for more entries.
            </p>
          ) : null}
        </>
      )}

      {openEntry ? (
        <Dialog
          title={`${openEntry.action} · ${openEntry.code}`}
          onClose={() => setOpenEntry(null)}
          footer={
            <Button variant="secondary" readOnlyAllowed onClick={() => setOpenEntry(null)}>
              Close
            </Button>
          }
        >
          <p className="audit-detail__reason">{roundWords(openEntry.reason)}</p>
          <dl className="audit-detail">
            <div>
              <dt>Actor</dt>
              <dd>{openEntry.actor}</dd>
            </div>
            <div>
              <dt>Subject</dt>
              <dd>{roundWords(openEntry.subject)}</dd>
            </div>
            <div>
              <dt>Time</dt>
              <dd>{openEntry.atFull ?? openEntry.at}</dd>
            </div>
            <div>
              <dt>Code</dt>
              <dd>{openEntry.code}</dd>
            </div>
          </dl>
          {openEntry.changes.length > 0 ? (
            <div className="audit-detail__changes">
              <h3>Before and after</h3>
              <div className="table-card">
                <table className="audit-table">
                  <thead>
                    <tr>
                      <th scope="col">Value</th>
                      <th scope="col">Before</th>
                      <th scope="col">After</th>
                    </tr>
                  </thead>
                  <tbody>
                    {openEntry.changes.map((change) => (
                      <tr key={change.label}>
                        <td>
                          <span className="cell-label">Value</span>
                          {change.label}
                        </td>
                        <td>
                          <span className="cell-label">Before</span>
                          {change.before}
                        </td>
                        <td>
                          <span className="cell-label">After</span>
                          {change.after}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          ) : null}
          {openEntry.details.length > 0 ? (
            <div className="audit-detail__changes">
              <h3>Recorded values</h3>
              <dl className="audit-detail">
                {openEntry.details.map((detail) => (
                  <div key={detail.label}>
                    <dt>{detail.label}</dt>
                    <dd>{detail.value}</dd>
                  </div>
                ))}
              </dl>
            </div>
          ) : null}
        </Dialog>
      ) : null}
    </div>
  );
}

export function AuditLogSkeleton() {
  return (
    <div className="view" role="status" aria-busy="true" aria-label="Loading audit log">
      <span className="visually-hidden">Loading audit log</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="90px" height={12} />
          <Skeleton width="360px" height={44} className="skeleton--title" />
          <Skeleton width="560px" height={14} />
          <Skeleton width="520px" height={14} />
          <Skeleton width="280px" height={14} />
        </div>
      </div>
      <div className="filter-bar skeleton-filter">
        <Skeleton width="100%" height={42} />
        <Skeleton width="100%" height={42} />
        <Skeleton width="80px" height={14} />
      </div>
      <div className="table-card">
        <div className="skeleton-header-row">
          <Skeleton width="60px" height={10} />
          <Skeleton width="44px" height={10} />
          <Skeleton width="72px" height={10} />
          <Skeleton width="54px" height={10} />
          <Skeleton width="54px" height={10} />
          <Skeleton width="38px" height={10} />
        </div>
        <div className="skeleton-table">
          {Array.from({ length: 9 }, (_, index) => (
            <div className="skeleton-row" key={index}>
              <Skeleton width="86px" height={12} />
              <Skeleton width="52px" height={12} />
              <Skeleton width="110px" height={12} />
              <Skeleton width="60px" height={12} />
              <Skeleton width="92%" height={12} />
              <Skeleton width="48px" height={12} />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
