import { useEffect, useMemo, useRef, useState } from "react";
import type { IconName } from "./icons";
import { Icon } from "./icons";
import type { EventSummary, ViewKey } from "./types";

type Command = {
  id: string;
  label: string;
  hint: string;
  icon: IconName;
  aliases?: string[];
  run: () => void;
};

export function CommandPalette({
  open,
  onClose,
  onNavigate,
  onAction,
  onToggleTheme,
  onOpenHelp,
  mode,
  botConfigured,
}: {
  open: boolean;
  onClose: () => void;
  onNavigate: (view: ViewKey) => void;
  onAction: (label: string) => void;
  onToggleTheme: () => void;
  onOpenHelp: () => void;
  mode?: EventSummary["mode"];
  /** Without a bot token, connecting is the action; the test comes after. */
  botConfigured: boolean;
}) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const paletteRef = useRef<HTMLDivElement | null>(null);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);

  const commands = useMemo<Command[]>(
    () => [
      {
        id: "mission",
        label: "Go to mission control",
        hint: "Overview",
        icon: "compass",
        run: () => onNavigate("mission"),
      },
      {
        id: "help",
        label: "Open help",
        hint: "How this app works",
        icon: "help",
        aliases: ["help", "guide", "glossary", "terms"],
        run: onOpenHelp,
      },
      {
        id: "setup",
        label: "Go to event setup",
        hint: "Event tools",
        icon: "plus",
        run: () => onNavigate("setup"),
      },
      {
        id: "people",
        label: "Go to participants",
        hint: "Event tools",
        icon: "users",
        aliases: ["people", "everyone", "participants"],
        run: () => onNavigate("people"),
      },
      {
        id: "plan",
        label: mode === "Queue" ? "Go to queue" : "Go to schedule planner",
        hint: "Event tools",
        icon: "shuffle",
        aliases:
          mode === "Queue" ? ["queue", "batches", "release"] : ["schedule", "planner", "matrix"],
        run: () => onNavigate("plan"),
      },
      {
        id: "reveal",
        label: "Go to reveal show",
        hint: "Show",
        icon: "play",
        aliases: ["reveal", "presenter", "publish"],
        run: () => onNavigate("reveal"),
      },
      {
        id: "audit",
        label: "Go to audit log",
        hint: "Records",
        icon: "audit",
        run: () => onNavigate("audit"),
      },
      {
        id: "settings",
        label: "Go to settings",
        hint: "Connection and storage",
        icon: "settings",
        aliases: ["notifications", "appearance", "theme"],
        run: () => onNavigate("settings"),
      },
      {
        id: "backups",
        label: "Go to backups",
        hint: "Backup folder and restore",
        icon: "download",
        aliases: ["backup", "restore", "delete backups"],
        run: () => onAction("Open backups"),
      },
      {
        id: "theme",
        label: "Toggle light and dark theme",
        hint: "Appearance",
        icon: "sun",
        run: onToggleTheme,
      },
      botConfigured
        ? {
            id: "connection",
            label: "Open connection settings",
            hint: "Connection",
            icon: "settings",
            run: () => onAction("Test connection"),
          }
        : {
            id: "connection",
            label: "Connect the bot",
            hint: "Connection",
            icon: "bot",
            run: () => onAction("Connect the bot"),
          },
    ],
    [botConfigured, onAction, onNavigate, onOpenHelp, onToggleTheme],
  );

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return commands;
    }
    return commands.filter((command) =>
      `${command.label} ${command.hint} ${(command.aliases ?? []).join(" ")}`
        .toLowerCase()
        .includes(needle),
    );
  }, [commands, query]);

  // The page behind the palette takes no focus or clicks while it is open.
  useEffect(() => {
    if (!open) {
      return;
    }
    const previous = document.activeElement as HTMLElement | null;
    const backdrop = paletteRef.current?.parentElement;
    const siblings = [...(backdrop?.parentElement?.children ?? [])].filter(
      (node): node is HTMLElement =>
        node !== backdrop && node instanceof HTMLElement && !node.hasAttribute("inert"),
    );
    for (const node of siblings) {
      node.setAttribute("inert", "");
    }
    return () => {
      for (const node of siblings) {
        node.removeAttribute("inert");
      }
      previous?.focus();
    };
  }, [open]);

  // Arrow keys move the active option; keep it in view in a long list.
  useEffect(() => {
    if (!open) {
      return;
    }
    const id = filtered[active]?.id;
    if (id) {
      document.getElementById(`palette-option-${id}`)?.scrollIntoView?.({ block: "nearest" });
    }
  }, [active, filtered, open]);

  useEffect(() => {
    if (!open) {
      return;
    }
    setQuery("");
    setActive(0);
    const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [open]);

  useEffect(() => {
    if (!open) {
      return;
    }
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      } else if (event.key === "Tab") {
        event.preventDefault();
        inputRef.current?.focus();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        setActive((value) => Math.min(value + 1, Math.max(0, filtered.length - 1)));
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        setActive((value) => Math.max(0, value - 1));
      } else if (event.key === "Enter") {
        const command = filtered[active];
        if (command) {
          event.preventDefault();
          command.run();
          onClose();
        }
      }
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [active, filtered, onClose, open]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="palette-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        ref={paletteRef}
      >
        <div className="palette__search">
          <Icon name="search" size={17} />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            placeholder="Jump to a view or run a host action"
            aria-label="Search commands"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded="true"
            aria-controls="palette-listbox"
            aria-activedescendant={
              filtered[active] ? `palette-option-${filtered[active].id}` : undefined
            }
          />
        </div>
        <ul className="palette__list" id="palette-listbox" role="listbox" aria-label="Commands">
          {filtered.map((command, index) => (
            <li key={command.id} role="presentation">
              <button
                type="button"
                id={`palette-option-${command.id}`}
                role="option"
                tabIndex={-1}
                aria-selected={index === active}
                className={`palette__item ${index === active ? "palette__item--active" : ""}`}
                onMouseEnter={() => setActive(index)}
                onFocus={() => setActive(index)}
                onClick={() => {
                  command.run();
                  onClose();
                }}
              >
                <Icon name={command.icon} size={16} />
                <span>{command.label}</span>
                <small>{command.hint}</small>
              </button>
            </li>
          ))}
        </ul>
        {/* The keys that work here, once, at the foot (visual review: the
            palette named only Esc). */}
        <p className="palette__keys" aria-hidden="true">
          <span>
            <kbd>↑</kbd> <kbd>↓</kbd> move
          </span>
          <span>
            <kbd>Enter</kbd> run
          </span>
          <span>
            <kbd>Esc</kbd> close
          </span>
        </p>
        {/* One status region stays in the palette; it speaks only when no
            command matches. */}
        <p className={filtered.length === 0 ? "palette__empty" : "visually-hidden"} role="status">
          {filtered.length === 0 ? `No commands match “${query}”.` : ""}
        </p>
      </div>
    </div>
  );
}
