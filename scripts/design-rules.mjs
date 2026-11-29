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

/** Composite a possibly translucent colour over an opaque colour. */
export function compositeColor(top, bottom) {
  const alpha = top.a + bottom.a * (1 - top.a);
  if (alpha === 0) {
    return { r: 0, g: 0, b: 0, a: 0 };
  }
  return {
    r: (top.r * top.a + bottom.r * bottom.a * (1 - top.a)) / alpha,
    g: (top.g * top.a + bottom.g * bottom.a * (1 - top.a)) / alpha,
    b: (top.b * top.a + bottom.b * bottom.a * (1 - top.a)) / alpha,
    a: alpha,
  };
}

/** WCAG 2.x relative luminance for an opaque colour. */
export function relativeLuminance(color) {
  const channel = (value) => {
    const scaled = value / 255;
    return scaled <= 0.04045
      ? scaled / 12.92
      : ((scaled + 0.055) / 1.055) ** 2.4;
  };
  return (
    0.2126 * channel(color.r) +
    0.7152 * channel(color.g) +
    0.0722 * channel(color.b)
  );
}

/** WCAG 2.x contrast ratio between two opaque colours. */
export function contrastRatio(foreground, background) {
  const a = relativeLuminance(foreground);
  const b = relativeLuminance(background);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

/**
 * Contrast after one group opacity is applied to the control. The element and
 * inherited opacity chain is passed as a single product. The background and
 * the text both blend toward the page, because group opacity applies to the
 * whole rendered control.
 */
export function contrastWithOpacity(
  foreground,
  background,
  page,
  opacity = 1,
) {
  const alpha = Math.max(0, Math.min(1, opacity));
  const renderedBackground = compositeColor(
    { ...background, a: (background.a ?? 1) * alpha },
    page,
  );
  const renderedForeground = compositeColor(
    { ...foreground, a: (foreground.a ?? 1) * alpha },
    renderedBackground,
  );
  return contrastRatio(renderedForeground, renderedBackground);
}

/**
 * True when a Refract render failed on the fixed 10 second
 * waitForFunction timeout, not on a real design finding. The caller retries
 * only this class of error.
 */
export function isRetryableRenderError(error) {
  const text = `${error?.name ?? ""} ${error?.message ?? ""}`;
  return /waitForFunction|did not become truthy|TimeoutError|timed out|timeout/i.test(
    text,
  );
}
