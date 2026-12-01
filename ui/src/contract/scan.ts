// The two source scans behind the UX contract tests (MSW-141, D-079).
//
// The scans read a view file as text and return the fields it renders and the
// primaries it offers. They are deliberately small: no parser, no React
// crawler, no hand-maintained model. Each element in scope is matched by its
// tag name only.

export type ScannedField = {
  tag: string;
  /** The `data-field` value, or null when the element declares none. */
  field: string | null;
  /** True when the value is an expression, resolved at render time. */
  dynamicField: boolean;
  /** `text` is free text, `choice` is a select, radio, checkbox, or picker. */
  widget: "text" | "choice";
  /** True when the element is disabled or read-only. */
  readOnly: boolean;
  line: number;
};

export type ScannedPrimary = {
  /** The `actionId` value, or null when the element declares none. */
  action: string | null;
  /** True when the value is an expression, resolved at render time. */
  dynamic: boolean;
  line: number;
};

/** The tags that render a field. A date-time picker is one field, not four. */
const FIELD_TAGS = ["input", "textarea", "select", "ZonedDateTimeInput"];

/**
 * The JSX element that starts at `start`, up to its closing `>`. Quotes and
 * braces are honoured, so an attribute expression may hold a `>`.
 */
function tagText(source: string, start: number): string {
  let quote: string | null = null;
  let braces = 0;
  for (let index = start; index < source.length; index += 1) {
    const char = source[index];
    if (quote) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === '"' || char === "'" || char === "`") {
      quote = char;
    } else if (char === "{") {
      braces += 1;
    } else if (char === "}") {
      braces -= 1;
    } else if (char === ">" && braces === 0) {
      return source.slice(start, index + 1);
    }
  }
  return source.slice(start);
}

function lineOf(source: string, index: number): number {
  return source.slice(0, index).split("\n").length;
}

function widgetOf(tag: string, text: string): ScannedField["widget"] {
  if (tag === "select" || tag === "ZonedDateTimeInput") return "choice";
  if (tag === "input" && /\btype="(?:radio|checkbox)"/.test(text)) return "choice";
  return "text";
}

/** Every field element in one source file. */
export function scanFields(source: string): ScannedField[] {
  const fields: ScannedField[] = [];
  const pattern = new RegExp(`<(${FIELD_TAGS.join("|")})\\b`, "g");
  for (const match of source.matchAll(pattern)) {
    const start = match.index ?? 0;
    const text = tagText(source, start);
    fields.push({
      tag: match[1]!,
      field: /(?:data-field|fieldId)="([^"]+)"/.exec(text)?.[1] ?? null,
      dynamicField:
        !/(?:data-field|fieldId)="/.test(text) && /(?:data-field|fieldId)=\{/.test(text),
      widget: widgetOf(match[1]!, text),
      readOnly: /\bdisabled\b|\breadOnly\b/.test(text),
      line: lineOf(source, start),
    });
  }
  return fields;
}

/**
 * Every primary or consequential button in one source file. A dynamic
 * `variant` counts: the button is a primary in at least one state. A `warn`
 * button carries a consequence, so it must be registered or recorded as
 * passive like the other two.
 */
export function scanPrimaries(source: string): ScannedPrimary[] {
  const primaries: ScannedPrimary[] = [];
  for (const match of source.matchAll(/<Button\b/g)) {
    const start = match.index ?? 0;
    const text = tagText(source, start);
    const primary = /variant="(?:primary|danger|warn)"/.test(text) || /variant=\{/.test(text);
    if (!primary) continue;
    const literal = /actionId="([^"]+)"/.exec(text)?.[1] ?? null;
    const dynamic = !literal && /actionId=\{/.test(text);
    primaries.push({ action: literal, dynamic, line: lineOf(source, start) });
  }
  return primaries;
}

/**
 * The scripted-flow steps that a file renders, in source order. A step is a
 * `data-flow-step` attribute on an element, or the `flowStep` prop of a Button.
 */
export function scanFlowSteps(source: string): string[] {
  const steps: string[] = [];
  for (const match of source.matchAll(/(?:data-flow-step|flowStep)="([^"]+)"/g)) {
    steps.push(match[1]!);
  }
  return steps;
}
