import { useId, useState } from "react";
import type { ReactNode } from "react";
import { messages } from "../../i18n";
import type { TermKey } from "./terms";

/**
 * One domain term with its definition in place (MSW-166). A dotted underline
 * says the word is defined. One click opens the definition; nothing navigates
 * and no question reaches a participant or a host flow.
 */
export function Term({
  term,
  children,
}: {
  term: TermKey;
  /** The words on the page, so the same word can read in the sentence. */
  children?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const entry = messages.terms[term];
  return (
    <span className="term-wrap">
      <button
        type="button"
        className="term"
        data-term={term}
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        {children ?? entry.label}
      </button>
      {open ? (
        <span className="term__definition" id={id} role="note" data-term-definition>
          {entry.definition}
        </span>
      ) : null}
    </span>
  );
}
