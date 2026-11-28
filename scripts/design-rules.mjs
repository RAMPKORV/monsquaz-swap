// Pure design-gate rules. scripts/design-check.mjs imports these, and
// scripts/design-rules.test.mjs tests them with node:test.

/** Snake case identifiers, placeholder data, and banned spec words. */
export const copyPatterns = [
  { id: "snake-case", pattern: /\b[a-z]+_[a-z0-9_]+\b/ },
  { id: "placeholder-handle", pattern: /\buser-\d+\b/ },
  { id: "lorem", pattern: /\blorem\b/i },
  { id: "item-n", pattern: /\bItem \d+\b/ },
  { id: "should", pattern: /\bshould\b/i },
  { id: "etc", pattern: /\betc\./i },
  { id: "eg", pattern: /\be\.g\./i },
  { id: "ie", pattern: /\bi\.e\./i },
  { id: "and-or", pattern: /\band\/or\b/i },
];

/** Return the copy-hygiene rule ids that a visible text string breaks. */
export function copyViolations(text) {
  return copyPatterns
    .filter(({ pattern }) => pattern.test(text))
    .map(({ id }) => id);
}

// Formatting and parsing. `new Date()` without an argument is allowed.
const dateCall =
  /\btoLocale(?:Date|Time)?String\s*\(|\bIntl\s*\.\s*DateTimeFormat\s*\(|\bDate\s*\.\s*parse\s*\(|\bnew\s+Date\s*\(\s*[^)\s]/g;

/**
 * Find date formatting calls outside the single formatter module.
 * Returns [{ line, match }].
 */
export function dateFormatterViolations(source) {
  const results = [];
  for (const match of source.matchAll(dateCall)) {
    results.push({
      line: source.slice(0, match.index).split("\n").length,
      match: match[0].replace(/\s+/g, ""),
    });
  }
  return results;
}

/**
 * Find uses of the brand pink tokens outside .brand and .reveal rules.
 * Token definitions inside :root and [data-theme] blocks are allowed.
 * Returns [{ line, selector }].
 */
export function pinkScopeViolations(css) {
  const results = [];
  const stripped = css.replace(/\/\*[\s\S]*?\*\//g, (comment) =>
    comment.replace(/[^\n]/g, " "),
  );
  for (const match of stripped.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selector = match[1].trim().replace(/\s+/g, " ");
    const body = match[2];
    if (!/var\(\s*--brand-pink/.test(body)) {
      continue;
    }
    if (/^(:root|\[data-theme)/.test(selector)) {
      continue;
    }
    const allowed = selector
      .split(",")
      .every((part) => /\.(brand|reveal)/.test(part));
    if (!allowed) {
      results.push({
        line: stripped.slice(0, match.index).split("\n").length +
          (match[1].match(/^\s*/)[0].split("\n").length - 1),
        selector,
      });
    }
  }
  return results;
}

/** True when a measured box meets the 24 by 24 CSS pixel target size. */
export function meetsTargetSize(width, height, minimum = 24) {
  return width + 0.5 >= minimum && height + 0.5 >= minimum;
}
