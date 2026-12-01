import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { messages } from "../../i18n";
import { HelpView, HELP_PAGES } from "./HelpView";
import { TERM_KEYS, type TermKey } from "./terms";

const SOURCE_ROOT = path.resolve(process.cwd(), "src");
const REQUIRED: TermKey[] = [
  "pack",
  "seed",
  "round",
  "claimCap",
  "reveal",
  "hole",
  "fillIn",
  "queue",
  "batch",
];

/** Every .ts/.tsx file under ui/src, except tests. */
function sourceFiles(directory: string): string[] {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      return sourceFiles(full);
    }
    if (!/\.tsx?$/.test(entry.name) || /\.test\.tsx?$/.test(entry.name)) {
      return [];
    }
    return [full];
  });
}

/** The term keys that the UI marks with data-term or a <Term> element. */
function markedTerms(text: string): TermKey[] {
  return [
    ...text.matchAll(/data-term="([A-Za-z]+)"/g),
    ...text.matchAll(/<Term\s+term="([A-Za-z]+)"/g),
  ].map((match) => match[1] as TermKey);
}

describe("help terms", () => {
  it("defines every domain term the five help screens use", () => {
    expect(messages.terms).toBeTypeOf("object");
    for (const key of REQUIRED) {
      expect(Object.keys(messages.terms)).toContain(key);
    }
    expect(TERM_KEYS.sort()).toEqual([...REQUIRED].sort());
  });

  it("resolves every term marker in the source to one definition", () => {
    const marked = sourceFiles(SOURCE_ROOT).flatMap((file) =>
      markedTerms(fs.readFileSync(file, "utf8")),
    );
    expect(marked.length).toBeGreaterThan(0);
    for (const key of marked) {
      expect(messages.terms).toHaveProperty(key);
    }
  });

  it("renders the term definition in place with one click", () => {
    render(<HelpView page="join" onPage={() => {}} />);
    const term = screen
      .getAllByRole("button", { name: messages.terms.claimCap.label })[0];
    expect(term).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(term);
    expect(term).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getAllByText(messages.terms.claimCap.definition)[0],
    ).toBeVisible();
  });

  for (const page of HELP_PAGES) {
    it(`renders the ${page.title} help page without an error`, () => {
      const { container } = render(
        <HelpView page={page.key} onPage={() => {}} />,
      );
      expect(
        screen.getByRole("heading", { level: 1, name: page.title }),
      ).toBeVisible();
      // Help stays read-only: no field and no host action.
      expect(container.querySelector("form, input, textarea, select")).toBeNull();
      expect(container.querySelector("[role='dialog']")).toBeNull();
    });
  }

  it("uses every term on a help page and wraps every use", () => {
    const used = new Set<TermKey>();
    for (const page of HELP_PAGES) {
      const { container } = render(
        <HelpView page={page.key} onPage={() => {}} />,
      );
      const body = container.querySelector("[data-help-body]");
      expect(body).not.toBeNull();

      for (const node of body!.querySelectorAll("[data-term]")) {
        used.add(node.getAttribute("data-term") as TermKey);
      }

      // No term label may appear in the prose unwrapped. A definition is
      // allowed to name other terms; it carries data-term-definition.
      const walker = document.createTreeWalker(
        body as HTMLElement,
        NodeFilter.SHOW_TEXT,
      );
      let node = walker.nextNode();
      while (node) {
        const parent = node.parentElement;
        const exempt =
          parent?.closest("[data-term]") ??
          parent?.closest("[data-term-definition]");
        if (!exempt) {
          for (const key of TERM_KEYS) {
            const label = messages.terms[key].label;
            const pattern = new RegExp(`\\b${label}\\b`, "i");
            if (pattern.test(node.textContent ?? "")) {
              throw new Error(
                `${page.title}: "${label}" is not a <Term>`,
              );
            }
          }
        }
        node = walker.nextNode();
      }
    }
    expect([...used].sort()).toEqual([...TERM_KEYS].sort());
  });

  it("keeps the help page and the glossary in the same words", () => {
    for (const key of TERM_KEYS) {
      const definition = messages.terms[key].definition;
      expect(definition.length).toBeGreaterThan(0);
      expect(definition.split(/\s+/).length).toBeLessThanOrEqual(25);
    }
    render(<HelpView page="rounds" onPage={() => {}} />);
    const term = screen.getAllByRole("button", {
      name: /^round$/i,
    })[0];
    fireEvent.click(term);
    const note = screen
      .getAllByRole("note")
      .find((node) => node.textContent === messages.terms.round.definition);
    expect(note).toBeDefined();
  });
});
