// The split button (MSW-289, D-098).
//
// The primary is the default length: one press runs it, exactly as before.
// The chevron opens a short menu of other lengths. The menu states the one
// consequence once, because every item differs only by its number. A host who
// prefers one hour keeps that choice for the session, so the next card starts
// on it.
//
// The lengths come from the action registry: the default, the menu, and the
// range of the free field. A card cannot offer a length that the registry
// does not name.
//
// The menu is a real `role="menu"`. Enter or Space presses the default, Down
// or Alt+Down opens the menu, the arrows move, and Escape closes the menu and
// returns the focus to the primary.

import { useContext, useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import type { KeyboardEvent } from "react";
import { Button, ReadOnlyContext } from "../components";
import { durationOf } from "../contract/actions";
import { Icon, type IconName } from "../icons";

// One remembered length per action, for this app session. It is not in the URL
// and not in the database: a restart begins on the default again.
const remembered = new Map<string, number>();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function remember(actionId: string, hours: number): void {
  remembered.set(actionId, hours);
  for (const listener of listeners) {
    listener();
  }
}

/** Clear the session memory. The tests use it; the app never does. */
export function resetRememberedHours(): void {
  remembered.clear();
  for (const listener of listeners) {
    listener();
  }
}

export type SplitButtonProps = {
  /**
   * The registered duration action (D-079, D-098). It stamps the primary and
   * names the default, the menu, the range, and the session memory.
   */
  actionId: string;
  /** The label for a length: "Extend 6 hours". */
  label: (hours: number) => string;
  /** The one consequence sentence, with the length substituted. */
  consequence: (hours: number) => string;
  /** The same consequence for the whole menu, with no length in it. */
  menuConsequence: string;
  onChoose: (hours: number) => void;
  variant?: "primary" | "secondary" | "quiet" | "danger";
  icon?: IconName;
  disabled?: boolean;
  /** A reason that replaces the consequence, such as the extension limit. */
  help?: string;
  /** The accessible name of the chevron and its menu. */
  menuLabel?: string;
  /** Opens the menu on mount. The design matrix uses it for the capture. */
  defaultOpen?: boolean;
};

export function SplitButton({
  actionId,
  label,
  consequence,
  menuConsequence,
  onChoose,
  variant = "secondary",
  icon,
  disabled = false,
  help,
  menuLabel = "Other lengths",
  defaultOpen = false,
}: SplitButtonProps) {
  const { defaultHours, alternatives, range } = durationOf(actionId);
  const [min, max] = range;
  const readOnly = useContext(ReadOnlyContext) !== null;
  const hours = useSyncExternalStore(subscribe, () => remembered.get(actionId) ?? defaultHours);
  const [open, setOpen] = useState(defaultOpen && !disabled);
  const [custom, setCustom] = useState("");
  const rootRef = useRef<HTMLDivElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const primaryId = useId();
  const menuId = useId();
  const menuHelpId = useId();
  const customId = useId();
  const customHelpId = useId();
  const helpId = useId();
  const customNumber = Number(custom);
  const customValid =
    custom.trim() !== "" &&
    Number.isInteger(customNumber) &&
    customNumber >= min &&
    customNumber <= max;

  // The menu opens on the current length, so the keyboard user is already
  // inside and one more Enter repeats the last choice.
  useEffect(() => {
    if (!open) {
      return;
    }
    const items = menuRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]');
    const current = Array.from(items ?? []).find((item) => item.dataset.hours === String(hours));
    (current ?? items?.[0])?.focus();
    // A choice closes the menu, so the length cannot change while it is open.
  }, [open, hours]);

  // A press anywhere else closes it and keeps the focus where the host put it.
  useEffect(() => {
    if (!open) {
      return;
    }
    function onPointerDown(event: PointerEvent) {
      if (!rootRef.current?.contains(event.target as Node)) {
        setOpen(false);
      }
    }
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [open]);

  function focusPrimary() {
    document.getElementById(primaryId)?.focus();
  }

  function close() {
    setOpen(false);
    setCustom("");
  }

  function choose(next: number) {
    remember(actionId, next);
    close();
    focusPrimary();
    onChoose(next);
  }

  function menuItems(): HTMLElement[] {
    return Array.from(menuRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? []);
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape" && open) {
      // The menu closes before a dialog behind it can close (MSW-289).
      event.preventDefault();
      event.stopPropagation();
      close();
      focusPrimary();
      return;
    }
    if (!open) {
      if (event.key === "ArrowDown" && !disabled && !readOnly) {
        event.preventDefault();
        setOpen(true);
      }
      return;
    }
    const list = menuItems();
    const index = list.indexOf(document.activeElement as HTMLElement);
    if (index === -1) {
      // The focus is in the free field: the arrows belong to the number.
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowUp" ? -1 : 1;
      list[(index + step + list.length) % list.length]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      list[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      list[list.length - 1]?.focus();
    }
  }

  return (
    <div className="split-button-field">
      <div className="split-button" ref={rootRef} onKeyDown={onKeyDown}>
        <Button
          id={primaryId}
          variant={variant}
          icon={icon}
          actionId={actionId}
          disabled={disabled}
          describedBy={helpId}
          onClick={() => choose(hours)}
        >
          {label(hours)}
        </Button>
        <button
          type="button"
          className={`split-button__toggle split-button__toggle--${variant}`}
          aria-label={menuLabel}
          aria-haspopup="menu"
          aria-expanded={open}
          aria-controls={open ? menuId : undefined}
          disabled={disabled || readOnly}
          onClick={() => (open ? close() : setOpen(true))}
        >
          <Icon name="chevron-down" size={16} />
        </button>
        {open ? (
          <div className="split-button__popup">
            {/* The consequence is beside the button already, so the menu
                names it only for a screen reader. */}
            <p className="visually-hidden" id={menuHelpId}>
              {menuConsequence}
            </p>
            <div
              className="split-button__menu"
              role="menu"
              aria-label={menuLabel}
              aria-describedby={menuHelpId}
              id={menuId}
              ref={menuRef}
            >
              {alternatives.map((choice) => (
                <button
                  key={choice}
                  type="button"
                  role="menuitem"
                  data-hours={choice}
                  className="split-button__item"
                  onClick={() => choose(choice)}
                >
                  <span>{label(choice)}</span>
                  {choice === hours ? (
                    <span className="split-button__current">
                      {choice === defaultHours ? "Default" : "Last used"}
                    </span>
                  ) : null}
                </button>
              ))}
            </div>
            <form
              className="split-button__custom"
              onSubmit={(event) => {
                event.preventDefault();
                if (customValid) {
                  choose(customNumber);
                }
              }}
            >
              <label className="field-label" htmlFor={customId}>
                Another length, in hours
              </label>
              <div className="split-button__custom-row">
                <input
                  id={customId}
                  data-field="extend-custom-hours"
                  className="input"
                  type="number"
                  inputMode="numeric"
                  min={min}
                  max={max}
                  step={1}
                  value={custom}
                  aria-describedby={customHelpId}
                  aria-invalid={custom.trim() !== "" && !customValid}
                  onChange={(event) => setCustom(event.target.value)}
                />
                <button type="submit" className="button button--secondary" disabled={!customValid}>
                  {customValid ? label(customNumber) : "Use this length"}
                </button>
              </div>
              <span className="field-help" id={customHelpId}>
                A whole number from {min} to {max}.
                {max > 24 && max % 24 === 0 ? ` ${max} hours is ${max / 24} days.` : ""}
              </span>
            </form>
          </div>
        ) : null}
      </div>
      <span className="field-help" id={helpId}>
        {help ?? consequence(hours)}
      </span>
    </div>
  );
}
