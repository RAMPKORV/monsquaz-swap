// The split button (MSW-289, D-098).
//
// The primary is the default duration: one press runs it, exactly as before.
// The chevron opens a short menu of other lengths, and each item says the same
// consequence as the primary with the number substituted. A host who prefers
// one hour keeps that choice for the session, so the next card starts on it.
//
// The menu is a real `role="menu"`. Enter or Space presses the default, Down
// or Alt+Down opens the menu, the arrows move, and Escape closes the menu and
// returns the focus to the primary.

import { useCallback, useContext, useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import type { KeyboardEvent } from "react";
import { Button, ReadOnlyContext } from "../components";
import { Icon, type IconName } from "../icons";
import { countOf } from "../i18n";

// One remembered duration per action family, for this app session. It is not
// in the URL and not in the database: a reload may start on the default.
const remembered = new Map<string, number>();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The remembered length for an action, or the fresh-session default. */
export function rememberedHours(key: string, fallback: number): number {
  return remembered.get(key) ?? fallback;
}

/** Remember the host's choice for the rest of the session. */
export function rememberHours(key: string, hours: number): void {
  remembered.set(key, hours);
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
  /** The registered action id (D-079). It stamps the primary. */
  actionId: string;
  /** The session-memory key: one per action family, not per card. */
  memoryKey: string;
  /** The fresh-session default, in hours. */
  defaultHours: number;
  /** Every length the menu offers, in hours. It includes the default. */
  alternatives: readonly number[];
  /** The label for a length: "Extend 6 hours". */
  label: (hours: number) => string;
  /** The one consequence sentence, with the length substituted. */
  consequence: (hours: number) => string;
  onChoose: (hours: number) => void;
  variant?: "primary" | "secondary" | "quiet" | "danger";
  icon?: IconName;
  disabled?: boolean;
  /** The allowed range of the free field. Omit it to hide the field. */
  custom?: { min: number; max: number };
  /** A reason that replaces the consequence, such as the extension limit. */
  help?: string;
  /** The accessible name of the menu. */
  menuLabel?: string;
  /** Opens the menu on mount. The design matrix uses it for the capture. */
  defaultOpen?: boolean;
};

export function SplitButton({
  actionId,
  memoryKey,
  defaultHours,
  alternatives,
  label,
  consequence,
  onChoose,
  variant = "secondary",
  icon,
  disabled = false,
  custom,
  help,
  menuLabel = "Other lengths",
  defaultOpen = false,
}: SplitButtonProps) {
  const readOnly = useContext(ReadOnlyContext) !== null;
  const hours = useSyncExternalStore(
    subscribe,
    useCallback(() => rememberedHours(memoryKey, defaultHours), [memoryKey, defaultHours]),
  );
  const [open, setOpen] = useState(defaultOpen);
  const [customValue, setCustomValue] = useState(() => String(hours));
  const [customError, setCustomError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const primaryId = useId();
  const menuId = useId();
  const customId = useId();
  const customNumber = Number(customValue);
  const customValid =
    custom !== undefined &&
    Number.isInteger(customNumber) &&
    customNumber >= custom.min &&
    customNumber <= custom.max;

  // The menu opens on its first item, so the keyboard user is already inside.
  useEffect(() => {
    if (open) {
      menuRef.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    }
  }, [open]);

  // A click anywhere else closes it and keeps the focus where the host put it.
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
    setCustomError(null);
  }

  function choose(next: number) {
    rememberHours(memoryKey, next);
    close();
    focusPrimary();
    onChoose(next);
  }

  function items(): HTMLElement[] {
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
    if (!open && event.key === "ArrowDown") {
      event.preventDefault();
      setOpen(true);
      return;
    }
    if (!open) {
      return;
    }
    const list = items();
    const index = list.indexOf(document.activeElement as HTMLElement);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowUp" ? -1 : 1;
      const next = index === -1 ? 0 : (index + step + list.length) % list.length;
      list[next]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      list[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      list.at(-1)?.focus();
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
            <div className="split-button__menu" role="menu" aria-label={menuLabel} id={menuId} ref={menuRef}>
              {alternatives.map((choice) => (
                <button
                  key={choice}
                  type="button"
                  role="menuitem"
                  className="split-button__item"
                  onClick={() => choose(choice)}
                >
                  <span className="split-button__item-label">{label(choice)}</span>
                  <span className="split-button__item-help">{consequence(choice)}</span>
                </button>
              ))}
            </div>
            {custom && !disabled ? (
              <div className="split-button__custom">
                <label className="field-label" htmlFor={customId}>
                  Another length, in hours
                </label>
                <div className="split-button__custom-row">
                  <input
                    id={customId}
                    className="input"
                    type="number"
                    min={custom.min}
                    max={custom.max}
                    value={customValue}
                    onChange={(event) => {
                      setCustomValue(event.target.value);
                      setCustomError(null);
                    }}
                  />
                  <button
                    type="button"
                    className="button button--secondary"
                    disabled={!customValid}
                    onClick={() => {
                      if (!customValid) {
                        setCustomError(`Enter a whole number from ${custom.min} to ${custom.max}.`);
                        return;
                      }
                      choose(customNumber);
                    }}
                  >
                    {customValid ? `Use ${countOf(customNumber, "hour")}` : "Use this length"}
                  </button>
                </div>
                <span className="field-help">
                  {customError ??
                    (customValid
                      ? consequence(customNumber)
                      : `Use a whole number from ${custom.min} to ${custom.max} hours.`)}
                </span>
              </div>
            ) : null}
          </div>
        ) : null}
      </div>
      <span className="field-help">{help ?? consequence(hours)}</span>
    </div>
  );
}
