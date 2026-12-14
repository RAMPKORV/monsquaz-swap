import { createPortal } from "react-dom";
import { createContext, useContext, useEffect, useId, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from "react";
import { Icon, type IconName } from "./icons";
import { reportProblem } from "./report";
import { formatZonedField, localZone, parseZonedField } from "./format";
import { assertAction } from "./contract/actions";

type ButtonVariant = "primary" | "secondary" | "quiet" | "danger" | "warn";

/**
 * The id of the element that says why the event is read-only on this computer
 * (MSW-271). A control inside the provider is off and names that reason, so a
 * screen-reader user meets the reason at the control, not only in the banner.
 */
export const ReadOnlyContext = createContext<string | null>(null);

/** The one description list of a control: its own help and the read-only reason. */
export function describedByOf(reason: string | null, describedBy?: string): string | undefined {
  return [describedBy, reason].filter(Boolean).join(" ") || undefined;
}

type ButtonProps = {
  children: ReactNode;
  id?: string;
  variant?: ButtonVariant;
  icon?: IconName;
  /** The registered action id. It stamps `data-action` and fails when unknown. */
  actionId?: string;
  /** The scripted-flow step that this button completes (MSW-141). */
  flowStep?: string;
  onClick?: () => void;
  disabled?: boolean;
  type?: "button" | "submit";
  className?: string;
  ariaLabel?: string;
  /** A one-line tooltip for a button whose name needs context. */
  title?: string;
  describedBy?: string;
  pressed?: boolean;
  ariaDisabled?: boolean;
  /**
   * The control only reads, exports, or acts on the read-only state itself,
   * so it stays usable while another computer owns the event (MSW-271).
   */
  readOnlyAllowed?: boolean;
};

export function Button({
  children,
  id,
  variant = "secondary",
  icon,
  actionId,
  flowStep,
  onClick,
  disabled,
  type = "button",
  className = "",
  ariaLabel,
  title,
  describedBy,
  pressed,
  ariaDisabled,
  readOnlyAllowed = false,
}: ButtonProps) {
  const readOnlyReason = useContext(ReadOnlyContext);
  const readOnly = readOnlyReason !== null && !readOnlyAllowed;
  return (
    <button
      id={id}
      type={type}
      data-action={actionId ? assertAction(actionId) : undefined}
      data-flow-step={flowStep}
      className={`button button--${variant} ${className}`.trim()}
      onClick={onClick}
      disabled={disabled || readOnly}
      data-read-only-allowed={readOnlyAllowed && readOnlyReason !== null ? "true" : undefined}
      aria-label={ariaLabel}
      title={title}
      aria-describedby={readOnly ? describedByOf(readOnlyReason, describedBy) : describedBy}
      aria-pressed={pressed}
      aria-disabled={ariaDisabled || undefined}
    >
      {icon ? <Icon name={icon} size={16} /> : null}
      <span>{children}</span>
    </button>
  );
}

export type StatusTone = "ok" | "warn" | "danger" | "muted" | "info";

export function statusIcon(tone: StatusTone): IconName {
  return tone === "ok"
    ? "check"
    : tone === "warn" || tone === "danger"
      ? "alert"
      : tone === "info"
        ? "clock"
        : // A neutral state is a fact, not an absence: a dot, not a minus.
          "dot";
}

/** Status uses the triple: icon, text, and color. Never color alone. */
export function StatusChip({
  tone,
  children,
  icon,
  plain = false,
}: {
  tone: StatusTone;
  children: ReactNode;
  icon?: IconName;
  /** Dense tables: icon and text in the status color, without the pill. */
  plain?: boolean;
}) {
  return (
    <span className={`status-chip status-chip--${tone}${plain ? " status-chip--plain" : ""}`}>
      <Icon name={icon ?? statusIcon(tone)} size={14} />
      <span>{children}</span>
    </span>
  );
}

// Compatibility name for screens that predate the status chip refactor.
// Prefer StatusChip in new code.
export function StatusPill({
  tone,
  children,
  icon,
  title,
}: {
  tone: StatusTone;
  children: ReactNode;
  icon?: IconName;
  title?: string;
}) {
  const chip = (
    <StatusChip tone={tone} icon={icon}>
      {children}
    </StatusChip>
  );
  return title ? <span title={title}>{chip}</span> : chip;
}

export function Eyebrow({
  children,
  as: Tag = "p",
  className = "",
  id,
}: {
  children: ReactNode;
  as?: "p" | "span" | "h2" | "h3";
  className?: string;
  id?: string;
}) {
  return (
    <Tag id={id} className={`eyebrow ${className}`.trim()}>
      {children}
    </Tag>
  );
}

/**
 * The Monsquaz Swap mark: a pink down-arrow beside a green up-arrow. Each
 * arrow has one darker bevel facet. The offset pair reads as "swap".
 */
export function BrandMark({ size = 24 }: { size?: number }) {
  return (
    <svg
      className="brand__mark"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <path className="brand__mark-down" d="M1 3h12L7 15z" />
      <path className="brand__mark-down-facet" d="M7 3h6L7 15z" />
      <path className="brand__mark-up" d="M11 21h12L17 9z" />
      <path className="brand__mark-up-facet" d="M17 9l6 12h-6z" />
    </svg>
  );
}

export function PageHeader({
  title,
  description,
  actions,
  titleId,
}: {
  eyebrow?: string;
  title: string;
  description: string;
  actions?: ReactNode;
  titleId?: string;
}) {
  return (
    <header className="page-header">
      <div className="page-header__copy">
        <h1 id={titleId} tabIndex={-1}>
          {title}
        </h1>
        <p className="page-header__description">{description}</p>
      </div>
      {actions ? <div className="page-header__actions">{actions}</div> : null}
    </header>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  description: string;
}) {
  const descriptionId = useId();
  return (
    <div className="toggle-row">
      <div className="toggle-row__copy">
        <span className="field-label">{label}</span>
        <span className="field-help" id={descriptionId}>
          {description}
        </span>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        aria-describedby={descriptionId}
        className={`toggle ${checked ? "toggle--on" : ""}`}
        onClick={() => onChange(!checked)}
      >
        <span className="toggle__thumb" />
      </button>
    </div>
  );
}

export function Skeleton({
  width,
  height = 16,
  className = "",
}: {
  width?: string;
  height?: number;
  className?: string;
}) {
  return (
    <span className={`skeleton ${className}`.trim()} style={{ width, height }} aria-hidden="true" />
  );
}

export function EmptyState({
  icon,
  title,
  detail,
  action,
}: {
  icon: IconName;
  title: string;
  detail: string;
  action?: ReactNode;
}) {
  return (
    <div className="state-panel">
      <span className="state-panel__icon">
        <Icon name={icon} size={28} />
      </span>
      <h2 tabIndex={-1}>{title}</h2>
      <p>{detail}</p>
      {action ? <div className="state-panel__action">{action}</div> : null}
    </div>
  );
}

/**
 * The one no-event panel. With no event, every event screen shows this and one
 * way to create the event. It is not an error: nothing has failed.
 */
export function NoEventState({ onOpenSetup }: { onOpenSetup: () => void }) {
  return (
    <EmptyState
      icon="calendar"
      title="No event yet"
      detail="Create an event first. This screen opens after you create one."
      action={
        <Button variant="primary" onClick={onOpenSetup}>
          Open event setup
        </Button>
      }
    />
  );
}

export function ErrorState({
  title = "Couldn't start",
  detail = "Your data is safe. Select Retry. If that does not help, restart the app. If it happens again, select Report the problem.",
  code = "MSW-UI-001",
  onRetry,
  headingLevel = 1,
}: {
  title?: string;
  detail?: string;
  code?: string;
  onRetry: () => void;
  /** 2 when the view keeps its own title above the error. */
  headingLevel?: 1 | 2;
}) {
  const Heading = headingLevel === 1 ? "h1" : "h2";
  const [copied, setCopied] = useState(false);
  const reportHelpId = useId();

  async function copyCode() {
    if (!navigator.clipboard) {
      return;
    }
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  }

  return (
    <div className="state-panel state-panel--error" role="alert">
      <span className="state-panel__icon">
        <Icon name="alert" size={28} />
      </span>
      <Heading tabIndex={-1}>{title}</Heading>
      <p>{detail}</p>
      <p className="error-code">
        Error code <code>{code}</code>
        <button type="button" className="link-button" onClick={copyCode}>
          {copied ? "Copied" : "Copy code"}
        </button>
      </p>
      <div className="state-panel__action">
        <Button variant="primary" icon="refresh" onClick={onRetry}>
          Retry
        </Button>
        <Button
          variant="secondary"
          onClick={() => void reportProblem(code)}
          describedBy={reportHelpId}
        >
          Report the problem
        </Button>
      </div>
      <p className="field-help" id={reportHelpId}>
        Report the problem opens a public GitHub issue with only the error code and the app version.
      </p>
    </div>
  );
}

function usable(element: HTMLElement | null): element is HTMLElement {
  return Boolean(
    element &&
    element !== document.body &&
    element.isConnected &&
    !element.hasAttribute("disabled") &&
    element.getAttribute("aria-disabled") !== "true",
  );
}

/**
 * Put focus back in the page. A dialog that a link opened has no previous
 * control, so the page heading takes the focus and shows the ring (MSW-278).
 */
function restoreFocus(preferred: HTMLElement | null, previous: HTMLElement | null) {
  for (const candidate of [
    preferred,
    previous,
    document.querySelector<HTMLElement>("#main h1"),
    document.getElementById("main"),
  ]) {
    if (!usable(candidate)) {
      continue;
    }
    candidate.focus();
    if (document.activeElement === candidate) {
      return;
    }
  }
}

export function Dialog({
  title,
  children,
  onClose,
  footer,
  labelledBy = "dialog-title",
  initialFocusId,
  describedBy,
  closeDisabled = false,
  returnFocusId,
  bodyClassName = "",
  busy = false,
  bodyRef,
  onKeyDown,
}: {
  title: string;
  children: ReactNode;
  onClose: () => void;
  footer: ReactNode;
  labelledBy?: string;
  initialFocusId?: string;
  describedBy?: string;
  closeDisabled?: boolean;
  returnFocusId?: string;
  bodyClassName?: string;
  busy?: boolean;
  bodyRef?: React.RefObject<HTMLDivElement | null>;
  /** A dialog-level shortcut (D-124): text entry and buttons keep their keys. */
  onKeyDown?: (event: ReactKeyboardEvent<HTMLDivElement>) => void;
}) {
  const closeRef = useRef<HTMLButtonElement | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const bodyNode = useRef<HTMLDivElement | null>(null);
  const [bodyOverflows, setBodyOverflows] = useState(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const closeDisabledRef = useRef(closeDisabled);
  closeDisabledRef.current = closeDisabled;
  const returnFocusRef = useRef(returnFocusId);
  returnFocusRef.current = returnFocusId;

  useEffect(() => {
    const active = document.activeElement;
    // A dialog that the URL opens has no control behind it: <body> takes no
    // focus, so it is not a restore target (MSW-278).
    const previous = active instanceof HTMLElement && active !== document.body ? active : null;
    const root = document.getElementById("root");
    const hadInert = root?.hasAttribute("inert") ?? false;
    const previousHidden = root?.getAttribute("aria-hidden") ?? null;
    if (root) {
      root.setAttribute("inert", "");
      root.setAttribute("aria-hidden", "true");
    }
    const initial =
      (initialFocusId ? document.getElementById(initialFocusId) : null) ??
      dialogRef.current?.querySelector<HTMLElement>(
        "input:not([disabled]), select:not([disabled]), textarea:not([disabled])",
      ) ??
      closeRef.current;
    initial?.focus();
    function onKey(event: KeyboardEvent) {
      // A nested listbox that handled Escape keeps the dialog open.
      if (event.defaultPrevented) {
        return;
      }
      if (event.key === "Escape") {
        if (!closeDisabledRef.current) {
          onCloseRef.current();
        }
        return;
      }
      if (event.key !== "Tab" || !dialogRef.current) {
        return;
      }
      const focusable = Array.from(
        dialogRef.current.querySelectorAll<HTMLElement>(
          'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], summary, [tabindex]:not([tabindex="-1"])',
        ),
      );
      if (focusable.length === 0) {
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (!dialogRef.current.contains(document.activeElement)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
        return;
      }
      const index = focusable.indexOf(document.activeElement as HTMLElement);
      if (index === -1) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
        return;
      }
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }
    const bodyHadNoScroll = document.body.classList.contains("no-scroll");
    document.body.classList.add("no-scroll");
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      if (!bodyHadNoScroll) {
        document.body.classList.remove("no-scroll");
      }
      if (root) {
        if (!hadInert) {
          root.removeAttribute("inert");
        }
        if (previousHidden === null) {
          root.removeAttribute("aria-hidden");
        } else {
          root.setAttribute("aria-hidden", previousHidden);
        }
      }
      const preferred = returnFocusRef.current
        ? document.getElementById(returnFocusRef.current)
        : null;
      restoreFocus(preferred, previous);
    };
  }, []);

  useEffect(() => {
    const body = bodyNode.current;
    if (!body) {
      return;
    }
    const check = () => {
      setBodyOverflows(body.scrollHeight > body.clientHeight + 1);
    };
    check();
    const frame = window.requestAnimationFrame(check);
    return () => window.cancelAnimationFrame(frame);
  });

  useEffect(() => {
    const body = bodyNode.current;
    if (!body) {
      return;
    }
    // A control that takes focus must be fully visible above the footer, even
    // at 640 px and 200% zoom (MSW-233).
    function onFocus(event: FocusEvent) {
      const target = event.target as HTMLElement | null;
      if (!target || !body?.contains(target)) {
        return;
      }
      target.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }
    body.addEventListener("focusin", onFocus);
    return () => body.removeEventListener("focusin", onFocus);
  }, []);

  return createPortal(
    <div className="dialog-backdrop" role="presentation">
      <div
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        aria-busy={busy || undefined}
        ref={dialogRef}
        onKeyDown={onKeyDown}
      >
        <div className="dialog__header">
          <h2 id={labelledBy} tabIndex={-1}>
            {title}
          </h2>
          <button
            type="button"
            className="icon-button"
            aria-label={
              closeDisabled ? "Close is unavailable while the action runs" : "Close dialog"
            }
            title={
              closeDisabled ? "The action is still running. Wait for it to finish." : undefined
            }
            disabled={closeDisabled}
            onClick={onClose}
            ref={closeRef}
          >
            <Icon name="x" size={18} />
          </button>
        </div>
        <div
          className={`dialog__body ${
            bodyOverflows ? "dialog__body--scroll-cue" : ""
          } ${bodyClassName}`.trim()}
          id={`${labelledBy}-body`}
          aria-busy={busy || undefined}
          ref={(node) => {
            bodyNode.current = node;
            if (bodyRef) {
              bodyRef.current = node;
            }
          }}
        >
          {children}
        </div>
        <div className="dialog__footer">
          {bodyOverflows ? <span className="dialog__more">Scroll for more</span> : null}
          {/* The actions stay together; a narrow dialog wraps the group, not
              the primary alone under the secondaries (MSW-249). */}
          <div className="dialog__actions">{footer}</div>
        </div>
      </div>
    </div>,
    document.body,
  );
}

export function Field({
  label,
  help,
  helpId,
  children,
  htmlFor,
}: {
  label: string;
  /** A sentence, or one line per choice with a line break between them. */
  help?: ReactNode;
  helpId?: string;
  children: ReactNode;
  htmlFor: string;
}) {
  return (
    <div className="field">
      <label className="field-label" htmlFor={htmlFor}>
        {label}
      </label>
      {children}
      {help ? (
        <p className="field-help" id={helpId}>
          {help}
        </p>
      ) : null}
    </div>
  );
}

/**
 * One date and time field for every screen (MSW-184): the app format, typed
 * on the keyboard, read in the event zone, which shows next to the field. A
 * value that cannot be read, or a time a spring clock change skips, says so
 * after the host leaves the field. The parent checks the allowed range.
 */
export function ZonedDateTimeInput({
  id,
  fieldId,
  value,
  zone,
  onChange,
  describedBy,
  invalid = false,
  ariaLabel,
  adjustHours,
}: {
  id: string;
  /** The `data-field` id that names the provenance entry (MSW-141). */
  fieldId?: string;
  value: string;
  zone?: string;
  onChange: (value: string) => void;
  describedBy?: string;
  invalid?: boolean;
  ariaLabel?: string;
  /** Quick adjustments in hours, shown as chips under the field. */
  adjustHours?: number[];
}) {
  const [left, setLeft] = useState(false);
  const zoneName = zone || localZone();
  const result = parseZonedField(value, zoneName);
  const problem = left && !result.ok ? result.reason : null;
  const describe = [describedBy, `${id}-zone`, problem ? `${id}-format-error` : null]
    .filter(Boolean)
    .join(" ");
  const adjust = (hours: number) => {
    if (!result.ok) {
      return;
    }
    onChange(formatZonedField(result.epoch + hours * 3_600, zoneName));
  };
  return (
    <span className="zoned-input">
      <span className="zoned-input__row">
        <input
          id={id}
          data-field={fieldId}
          className="input"
          type="text"
          inputMode="text"
          autoComplete="off"
          spellCheck={false}
          placeholder="27 Nov 2026 · 19:35"
          aria-label={ariaLabel}
          aria-describedby={describe}
          aria-invalid={invalid || problem !== null || undefined}
          value={value}
          onChange={(event) => onChange(event.target.value)}
          onBlur={() => setLeft(true)}
        />
        <span className="zoned-input__zone" id={`${id}-zone`}>
          {zoneName}
        </span>
      </span>
      {adjustHours && adjustHours.length > 0 && result.ok ? (
        <span className="zoned-input__adjust">
          {adjustHours.map((hours) => (
            <button key={hours} type="button" className="chip" onClick={() => adjust(hours)}>
              +{hours} h
            </button>
          ))}
        </span>
      ) : null}
      {problem ? (
        <span className="field-help field-help--danger" id={`${id}-format-error`} role="alert">
          {problem === "gap"
            ? `${value.trim()} does not exist in ${zoneName}: the clocks move forward. Choose a later time.`
            : "Type the date and time like 27 Nov 2026 19:35."}
        </span>
      ) : null}
    </span>
  );
}
