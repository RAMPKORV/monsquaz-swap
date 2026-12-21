// One person picker for every host screen that needs a Discord account.
//
// Search is a prefix search over the saved server's names and usernames. A
// pasted id, mention, or profile link is the exact fallback. Results live in
// this component's state for the open dialog only; nothing is stored.
import { useEffect, useRef, useState } from "react";
import { Button } from "../components";
import { resolveBotMember, searchBotMembers } from "../data/client";
import type { MemberOption } from "../types";

export type PersonPickerProps = {
  id: string;
  label: string;
  /** The chosen account id. */
  value: string;
  selected: MemberOption | null;
  onChange: (person: MemberOption | null) => void;
  /** id -> reason. A match stays visible and disabled. */
  exclude?: ReadonlyMap<string, string>;
  /** Show the paste id, mention, or profile-link fallback. */
  allowPaste?: boolean;
  /** Block needs an exact account even when the person is not in the server. */
  allowNonMember?: boolean;
  disabled?: boolean;
  autoFocus?: boolean;
  placeholder?: string;
};

const MIN_QUERY = 2;

export function PersonPicker({
  id,
  label,
  value,
  selected,
  onChange,
  exclude,
  allowPaste = true,
  allowNonMember = false,
  disabled = false,
  autoFocus = false,
  placeholder = "Type a name or username",
}: PersonPickerProps) {
  const listId = `${id}-list`;
  const helpId = `${id}-help`;
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [people, setPeople] = useState<MemberOption[]>([]);
  const [truncated, setTruncated] = useState(false);
  const [loading, setLoading] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [active, setActive] = useState(-1);
  const [paste, setPaste] = useState("");
  const [pasting, setPasting] = useState(false);
  const [pasteProblem, setPasteProblem] = useState<string | null>(null);
  const request = useRef(0);
  const input = useRef<HTMLInputElement | null>(null);
  // Change clears the pick: put the host back in the search field.
  const focusAfterClear = useRef(false);
  const focusChange = useRef(false);
  const changeId = `${id}-change`;

  const shown = people.filter((person) => !person.bot);

  useEffect(() => {
    if (focusAfterClear.current && selected === null) {
      focusAfterClear.current = false;
      input.current?.focus();
    }
  }, [selected]);

  useEffect(() => {
    if (selected && selected.id === value && focusChange.current) {
      focusChange.current = false;
      window.requestAnimationFrame(() => document.getElementById(changeId)?.focus());
    }
  }, [selected, value, changeId]);

  useEffect(() => {
    const ticket = request.current + 1;
    request.current = ticket;
    if (disabled || selected) {
      return;
    }
    const text = query.trim();
    if (text.length < MIN_QUERY) {
      window.queueMicrotask(() => {
        setPeople([]);
        setTruncated(false);
        setLoading(false);
        setProblem(null);
        setActive(-1);
      });
      return;
    }
    const timer = window.setTimeout(() => {
      setLoading(true);
      setProblem(null);
      void searchBotMembers(text)
        .then((result) => {
          if (request.current !== ticket) {
            return;
          }
          setPeople(result.members);
          setTruncated(result.truncated);
          setActive(result.members.length > 0 ? 0 : -1);
          setOpen(true);
        })
        .catch((error: unknown) => {
          if (request.current !== ticket) {
            return;
          }
          setPeople([]);
          setProblem(
            typeof error === "string"
              ? error
              : error instanceof Error
                ? error.message
                : "The search failed. Try again.",
          );
        })
        .finally(() => {
          if (request.current === ticket) {
            setLoading(false);
          }
        });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [query, disabled, selected]);

  useEffect(() => {
    if (autoFocus) {
      input.current?.focus();
    }
  }, [autoFocus]);

  function choose(person: MemberOption) {
    if (exclude?.has(person.id)) {
      return;
    }
    focusChange.current = true;
    onChange(person);
    setQuery("");
    setOpen(false);
    setPaste("");
    setPasteProblem(null);
  }

  function onKeyDown(event: React.KeyboardEvent<HTMLInputElement>) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) {
        setOpen(true);
        return;
      }
      const count = shown.length;
      if (count === 0) {
        return;
      }
      setActive((current) => {
        if (event.key === "ArrowDown") {
          return (current + 1) % count;
        }
        return (current - 1 + count) % count;
      });
      return;
    }
    if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      setActive(event.key === "Home" ? 0 : Math.max(0, shown.length - 1));
      return;
    }
    if (event.key === "Enter" && open && active >= 0) {
      event.preventDefault();
      const person = shown[active];
      if (person) {
        choose(person);
      }
      return;
    }
    if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
    }
  }

  async function resolvePaste() {
    const text = paste.trim();
    if (text.length === 0) {
      setPasteProblem("Paste a user id, mention, or profile link.");
      return;
    }
    setPasting(true);
    setPasteProblem(null);
    try {
      const result = await resolveBotMember(text);
      if (!result.isMember && !allowNonMember) {
        setPasteProblem("This person is not in the server. Ask them to join, then try again.");
        return;
      }
      if (result.person.bot) {
        setPasteProblem("This account is a bot. Choose a person.");
        return;
      }
      choose(result.person);
    } catch (error) {
      setPasteProblem(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The account check failed. Try again.",
      );
    } finally {
      setPasting(false);
    }
  }

  if (selected && selected.id === value) {
    return (
      <div className="person-picker" data-field={id}>
        <span className="field-label">{label}</span>
        <div className="person-picker__chosen">
          <span className="person-picker__avatar" aria-hidden="true">
            {selected.name.slice(0, 1).toUpperCase()}
          </span>
          <span>
            <strong>{selected.name}</strong>
            {selected.username ? (
              <span className="person-picker__handle">@{selected.username}</span>
            ) : null}
            {selected.pending ? (
              <span className="field-help">This person has not finished the server screening.</span>
            ) : null}
          </span>
          <Button
            id={changeId}
            variant="secondary"
            onClick={() => {
              focusAfterClear.current = true;
              onChange(null);
            }}
            disabled={disabled}
          >
            Change
          </Button>
        </div>
      </div>
    );
  }

  // The combobox points at the list only while the list is in the DOM.
  const listShown = open && query.trim().length >= MIN_QUERY;
  return (
    <div className="person-picker" data-field={id}>
      <label className="field-label" htmlFor={id}>
        {label}
      </label>
      <div>
        <input
          ref={input}
          id={id}
          className="input"
          type="text"
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={listShown}
          aria-controls={listShown ? listId : undefined}
          aria-activedescendant={listShown && active >= 0 ? `${listId}-${active}` : undefined}
          aria-describedby={helpId}
          autoComplete="off"
          spellCheck={false}
          disabled={disabled}
          placeholder={placeholder}
          value={query}
          onChange={(event) => {
            // A new query owns the list. Old results never stand in for a
            // query the host has already replaced.
            setQuery(event.target.value);
            setPeople([]);
            setTruncated(false);
            setProblem(null);
            setActive(-1);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={onKeyDown}
        />
        {loading ? (
          <span className="person-picker__status" role="status">
            Searching the server…
          </span>
        ) : null}
      </div>
      <p className="field-help" id={helpId}>
        Search by name or username. A bot cannot join. Two letters or more.
      </p>
      {listShown ? (
        <ul className="person-picker__list" id={listId} role="listbox" aria-label={label}>
          {shown.map((person, index) => {
            const reason = exclude?.get(person.id);
            return (
              <li key={person.id}>
                <button
                  type="button"
                  id={`${listId}-${index}`}
                  role="option"
                  tabIndex={-1}
                  aria-selected={index === active}
                  className="person-picker__option"
                  disabled={Boolean(reason)}
                  onMouseEnter={() => setActive(index)}
                  onClick={() => choose(person)}
                >
                  <span className="person-picker__avatar" aria-hidden="true">
                    {person.name.slice(0, 1).toUpperCase()}
                  </span>
                  <span>
                    <strong>{person.name}</strong>
                    <span className="person-picker__handle">@{person.username}</span>
                    {reason ? <span className="field-help">{reason}</span> : null}
                  </span>
                </button>
              </li>
            );
          })}
          {shown.length === 0 && !loading ? (
            <li className="person-picker__empty">
              No person in this server matches “{query.trim()}”.
            </li>
          ) : null}
        </ul>
      ) : null}
      {truncated ? <p className="field-help">More people match. Type more letters.</p> : null}
      {problem ? (
        <p className="field-help field-help--danger" role="alert">
          {problem}
        </p>
      ) : null}
      {allowPaste ? (
        <details className="person-picker__paste">
          <summary>Paste a user id, mention, or profile link</summary>
          <div className="person-picker__paste-row">
            <input
              className="input"
              type="text"
              aria-label="User id, mention, or profile link"
              placeholder="123456789012345678"
              value={paste}
              disabled={disabled || pasting}
              onChange={(event) => setPaste(event.target.value)}
            />
            <Button variant="secondary" onClick={() => void resolvePaste()} disabled={pasting}>
              {pasting ? "Checking…" : "Check account"}
            </Button>
          </div>
          {pasteProblem ? (
            <p className="field-help field-help--danger" role="alert">
              {pasteProblem}
            </p>
          ) : (
            <p className="field-help">
              Use this when search does not find the person.{" "}
              {allowNonMember
                ? "The account can be outside this server."
                : "The account must be in this server."}
            </p>
          )}
        </details>
      ) : null}
    </div>
  );
}
