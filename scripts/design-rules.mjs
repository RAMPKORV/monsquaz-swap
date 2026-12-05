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

/**
 * Check the shell zones from a measured snapshot. The menu belongs to the
 * shell, not to the page: the first sidebar item, the last utility item, the
 * top bar, and the band stay inside the viewport, before and after the main
 * content scrolls. The sidebar never scrolls as a whole; only the event-step
 * zone and the main content may scroll.
 * Returns one message per violation.
 */
export function shellViolations(snapshot) {
  const { viewport, atTop, atBottom, pageScroll } = snapshot;
  const messages = [];
  const inside = (rect) =>
    rect !== null &&
    rect.top >= -0.5 &&
    rect.left >= -0.5 &&
    rect.right <= viewport.width + 0.5 &&
    rect.bottom <= viewport.height + 0.5;
  const label = (rect) =>
    rect === null
      ? "missing"
      : `${Math.round(rect.left)},${Math.round(rect.top)}..${Math.round(rect.right)},${Math.round(rect.bottom)}`;

  for (const [phase, state] of [
    ["at the top", atTop],
    ["after the content scrolled", atBottom],
  ]) {
    for (const [name, rect] of [
      ["the first sidebar item", state.first],
      ["the last utility item", state.last],
      ["the top bar", state.topbar],
      ["the round band", state.band],
    ]) {
      if (!inside(rect)) {
        messages.push(`${name} is outside the viewport ${phase}: ${label(rect)}`);
      }
    }
    if (state.sidebarScrollTop > 0.5) {
      messages.push(
        `the sidebar scrolled as a whole ${phase}: ${Math.round(state.sidebarScrollTop)}px`,
      );
    }
  }

  if (pageScroll > 0.5) {
    messages.push(`the page scrolled ${Math.round(pageScroll)}px, so only the content may scroll`);
  }
  return messages;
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

// ------------------------------------------------------------ fixed-overlay

/**
 * Collect fixed and sticky overlays and the text and controls that scroll
 * beneath them. Runs in the browser through page.evaluate, so it must not use
 * outer variables. Each scroll container moves to its end first, so the
 * verdicts measure the furthest point a person can reach, then the position
 * is restored. Returns plain records; overlayVerdicts() decides which pairs
 * are hits.
 */
export function collectOverlayPairsInPage(rule) {
  const scrollers = [...document.querySelectorAll(rule.scroller)];
  const restored = scrollers.map((element) => element.scrollTop);
  for (const element of scrollers) {
    element.scrollTop = element.scrollHeight;
  }
  const describe = (element) =>
    element.tagName.toLowerCase() +
    [...element.classList]
      .filter((name) => !/--/.test(name))
      .slice(0, 2)
      .map((name) => `.${name}`)
      .join("");
  const visible = (element) => {
    if (element.closest(rule.ignore)) return false;
    if (
      element.checkVisibility &&
      !element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
    ) {
      return false;
    }
    const style = getComputedStyle(element);
    return (
      style.display !== "none" &&
      style.visibility !== "hidden" &&
      Number(style.opacity) !== 0
    );
  };
  const inScroller = (element) => {
    for (let node = element.parentElement; node; node = node.parentElement) {
      if (scrollers.includes(node)) return true;
    }
    return false;
  };
  const rectOf = (box) => ({
    top: box.top,
    bottom: box.bottom,
    left: box.left,
    right: box.right,
  });
  const boxOf = (source) => rectOf(source.getBoundingClientRect());
  const overlayElements = [];
  const overlays = [];
  for (const element of document.querySelectorAll("*")) {
    const position = getComputedStyle(element).position;
    if (position !== "fixed" && position !== "sticky") continue;
    if (!visible(element)) continue;
    const rect = boxOf(element);
    if (rect.right - rect.left < 1 || rect.bottom - rect.top < 1) continue;
    overlayElements.push(element);
    overlays.push({ describe: describe(element), position, rect });
  }
  // The index of the overlay an atom belongs to, or -1. A footer's own
  // buttons are not covered by the footer; another overlay over them is.
  const overlayOf = (element) =>
    overlayElements.findIndex((overlay) => overlay.contains(element));
  const atoms = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const parent = node.parentElement;
    if (!parent || !node.textContent.trim()) continue;
    if (parent.closest("script, style, noscript, option, textarea, .visually-hidden")) continue;
    if (parent.closest("details:not([open])")) continue;
    if (!inScroller(parent) || !visible(parent)) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    const rects = [...range.getClientRects()]
      .filter((box) => box.width > 1 && box.height > 1)
      .map(rectOf);
    if (rects.length > 0) {
      atoms.push({
        describe: describe(parent),
        text: node.textContent.trim().slice(0, 40),
        control: false,
        overlay: overlayOf(parent),
        rects,
      });
    }
  }
  const controls =
    "button, a[href], input:not([type=hidden]), select, textarea, summary, [role=button], [role=switch]";
  for (const element of document.querySelectorAll(controls)) {
    if (element.closest("details:not([open])")) continue;
    if (!inScroller(element) || !visible(element)) continue;
    const rect = boxOf(element);
    if (rect.right - rect.left < 1 || rect.bottom - rect.top < 1) continue;
    atoms.push({
      describe: describe(element),
      text: (element.textContent || element.getAttribute("aria-label") || "")
        .trim()
        .slice(0, 40),
      control: true,
      overlay: overlayOf(element),
      rects: [rect],
    });
  }
  for (let index = 0; index < scrollers.length; index += 1) {
    scrollers[index].scrollTop = restored[index];
  }
  const scrollportBottom = scrollers.reduce(
    (lowest, element) => Math.max(lowest, element.getBoundingClientRect().bottom),
    0,
  );
  return { overlays, atoms, scrollportBottom };
}

/**
 * The pairs where a bottom-anchored fixed or sticky overlay covers text or a
 * control at the end of the scroll. At the end of the scroll the content
 * cannot move up again, so a bottom bar hides it for good. A header that pins
 * to the top edge is not a hit: the rows beneath it scroll into reach. A pair
 * is a hit when both boxes overlap by more than minOverlapPx. Returns
 * [{ overlay, atom }].
 */
export function overlayVerdicts(pairs, rule) {
  const minimum = rule.minOverlapPx ?? 2;
  const bottom = pairs.scrollportBottom;
  const hits = [];
  for (const [index, overlay] of pairs.overlays.entries()) {
    // A top-anchored header or a popup away from the bottom can be scrolled
    // clear, so it is not a hit.
    const height = overlay.rect.bottom - overlay.rect.top;
    if (bottom !== undefined && overlay.rect.bottom < bottom - height) continue;
    for (const atom of pairs.atoms) {
      if (atom.overlay === index) continue;
      for (const rect of atom.rects) {
        const width =
          Math.min(overlay.rect.right, rect.right) -
          Math.max(overlay.rect.left, rect.left);
        const overlap =
          Math.min(overlay.rect.bottom, rect.bottom) -
          Math.max(overlay.rect.top, rect.top);
        if (width > minimum && overlap > minimum) {
          hits.push({ overlay, atom });
          break;
        }
      }
    }
  }
  return hits;
}

// ----------------------------------------------------------- block-rhythm

/**
 * Collect the vertical gaps between stacked blocks. This runs in the browser
 * through page.evaluate, so it must not use outer variables. The direct
 * children of the main region, the view, and a card body are measured. The
 * rendered gap already includes margin collapse: the larger margin wins.
 * A banner-like block also records the gap to the first heading that follows
 * it. Returns plain records; blockRhythmVerdicts() decides which ones fail.
 */
export function collectBlockRhythmInPage(rule) {
  const visible = (element) => {
    if (element.closest("[aria-hidden='true'], .visually-hidden")) return false;
    const style = getComputedStyle(element);
    if (
      style.display === "none" ||
      style.visibility === "hidden" ||
      Number(style.opacity) === 0
    ) {
      return false;
    }
    return true;
  };
  const inFlow = (element) => {
    if (!visible(element)) return false;
    const style = getComputedStyle(element);
    if (
      style.display === "contents" ||
      style.position === "absolute" ||
      style.position === "fixed" ||
      style.position === "sticky"
    ) {
      return false;
    }
    return element.getBoundingClientRect().height > 1;
  };
  const describe = (element) =>
    element.tagName.toLowerCase() +
    [...element.classList]
      .filter((name) => !/--/.test(name))
      .slice(0, 2)
      .map((name) => `.${name}`)
      .join("");
  const records = [];
  for (const selector of rule.containers) {
    for (const box of document.querySelectorAll(selector)) {
      const children = [...box.children].filter(inFlow);
      for (let index = 1; index < children.length; index += 1) {
        const a = children[index - 1];
        const b = children[index];
        const aRect = a.getBoundingClientRect();
        const bRect = b.getBoundingClientRect();
        // Two blocks in one row are not a vertical stack.
        const overlap =
          Math.min(aRect.right, bRect.right) - Math.max(aRect.left, bRect.left);
        const narrow = Math.min(aRect.width, bRect.width);
        if (overlap < Math.min(16, narrow * 0.25)) continue;
        records.push({
          kind: "gap",
          container: describe(box),
          a: describe(a),
          b: describe(b),
          bHeading: (rule.headings ?? "")
            .split(",")
            .some((selector) => b.matches(selector.trim())),
          gap: Math.round((bRect.top - aRect.bottom) * 10) / 10,
        });
      }
    }
  }
  for (const banner of document.querySelectorAll(rule.banner.join(", "))) {
    if (!inFlow(banner)) continue;
    let next = banner.nextElementSibling;
    while (next && !inFlow(next)) next = next.nextElementSibling;
    if (!next) continue;
    const heading = next.matches(rule.headings)
      ? next
      : next.querySelector(rule.headings);
    if (!heading || !inFlow(heading)) continue;
    const gap = heading.getBoundingClientRect().top - banner.getBoundingClientRect().bottom;
    records.push({
      kind: "banner",
      container: describe(banner),
      a: describe(banner),
      b: describe(heading),
      gap: Math.round(gap * 10) / 10,
    });
  }
  return records;
}

/**
 * Decide which stacked gaps break the block rhythm.
 * - gap: the rendered space between two adjacent siblings must be a step of
 *   the rhythm scale.
 * - banner: a banner-like block followed by a heading must have at least the
 *   standard step before it, so the two do not read as one block.
 * Returns [{ kind, reason, record }].
 */
export function blockRhythmVerdicts(records, rule) {
  const scale = rule.scale ?? [];
  const tolerance = rule.tolerancePx ?? 0.5;
  const standard = rule.standardStepPx ?? 16;
  const failures = [];
  for (const record of records) {
    if (record.kind === "banner") {
      if (record.gap < standard - tolerance) {
        failures.push({
          kind: "banner",
          reason: `banner to heading gap ${record.gap} < ${standard}`,
          record,
        });
      }
      continue;
    }
    // A section heading needs real air above it. A zero gap is a valid step
    // for text lines, but not for a heading that starts a new block.
    if (record.bHeading && record.gap < standard - tolerance) {
      failures.push({
        kind: "heading",
        reason: `heading gap ${record.gap} < ${standard}`,
        record,
      });
      continue;
    }
    if (!scale.some((step) => Math.abs(record.gap - step) <= tolerance)) {
      failures.push({
        kind: "gap",
        reason: `gap ${record.gap} is not a rhythm step`,
        record,
      });
    }
  }
  return failures;
}

// ------------------------------------------------------- trailing-adornment

/** Read the right inset from a computed background position. */
export function rightInsetFromPosition(position) {
  if (!position) return null;
  const text = position.trim();
  if (text === "right" || text === "100%") return 0;
  const calc = text.match(/^calc\(\s*100%\s*-\s*(-?\d+(?:\.\d+)?)px\s*\)$/);
  return calc ? Number(calc[1]) : null;
}

/**
 * Collect the trailing adornment of each field. This runs in the browser
 * through page.evaluate, so it must not use outer variables. A trailing
 * adornment is a DOM element marked with the adornment selector, a background
 * image that belongs to the control (a select chevron), or a native select
 * chevron that no token can place.
 * Returns plain records; adornmentVerdicts() decides which ones fail.
 */
export function collectAdornmentsInPage(rule) {
  const visible = (element) => {
    if (element.closest("[aria-hidden='true'], .visually-hidden")) return false;
    const style = getComputedStyle(element);
    return !(
      style.display === "none" ||
      style.visibility === "hidden" ||
      Number(style.opacity) === 0
    );
  };
  const describe = (element) =>
    element.tagName.toLowerCase() +
    [...element.classList]
      .filter((name) => !/--/.test(name))
      .slice(0, 2)
      .map((name) => `.${name}`)
      .join("");
  const backgroundFields = rule.backgroundFields.join(", ");
  const records = [];
  for (const field of document.querySelectorAll(rule.fields.join(", "))) {
    if (!visible(field)) continue;
    const style = getComputedStyle(field);
    const textInset = Number.parseFloat(style.paddingLeft) || 0;
    let inset = null;
    let kind = null;
    const mark = field.querySelector(rule.adornment);
    if (mark && visible(mark)) {
      const border = Number.parseFloat(style.borderRightWidth) || 0;
      inset =
        field.getBoundingClientRect().right -
        border -
        mark.getBoundingClientRect().right;
      kind = "element";
    } else if (
      field.matches(backgroundFields) &&
      style.appearance === "none" &&
      style.backgroundImage !== "none"
    ) {
      const position = style.backgroundPositionX.trim();
      const calc = position.match(/^calc\(\s*100%\s*-\s*(-?\d+(?:\.\d+)?)px\s*\)$/);
      if (calc) {
        inset = Number(calc[1]);
      } else if (position === "right" || position === "100%") {
        inset = 0;
      }
      kind = "background";
    } else if (field.matches(backgroundFields) && style.appearance !== "none") {
      // The browser draws this chevron at an inset that no token controls.
      kind = "native";
    }
    if (kind === null) continue;
    if (kind !== "native" && inset === null) continue;
    records.push({
      field: describe(field),
      kind,
      textInset: Math.round(textInset * 10) / 10,
      inset: inset === null ? null : Math.round(inset * 10) / 10,
    });
  }
  return records;
}

/**
 * Decide which trailing adornments are lopsided. The adornment's distance to
 * the control's inner right edge must equal the left text inset, within
 * tolerancePx. A native chevron has no token, so it fails: the control must
 * use the shared inset instead. Returns [{ kind, reason, record }].
 */
export function adornmentVerdicts(records, rule) {
  const tolerance = rule.tolerancePx ?? 1;
  const failures = [];
  for (const record of records) {
    if (record.kind === "native") {
      failures.push({
        kind: "native",
        reason: "native chevron; no shared inset token",
        record,
      });
      continue;
    }
    if (Math.abs(record.textInset - record.inset) > tolerance) {
      failures.push({
        kind: record.kind,
        reason: `trailing inset ${record.inset} != text inset ${record.textInset}`,
        record,
      });
    }
  }
  return failures;
}

// ------------------------------------------------------------ unstyled-class

/** Split a selector on top-level commas or combinators, outside parentheses. */
function splitTopLevel(text, separators) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (const character of text) {
    if (character === "(" || character === "[") depth += 1;
    if (character === ")" || character === "]") depth -= 1;
    if (depth === 0 && separators.includes(character)) {
      parts.push(current);
      current = "";
      continue;
    }
    current += character;
  }
  parts.push(current);
  return parts.map((part) => part.trim()).filter(Boolean);
}

/**
 * The classes that one complex selector styles on its own: the selector is a
 * single compound (no combinator), such as `.x`, `.x:hover`, `button.x`, or
 * `.y.x`. A contextual rule (`.p .x`, `.p > .x`) styles .x only in one place,
 * so it does not prove a base rule exists.
 */
function subjectOf(selector) {
  const compounds = splitTopLevel(selector, [" ", ">", "+", "~"]);
  if (compounds.length !== 1) return new Set();
  let subject = compounds[0];
  // A class inside :not() or :has() does not style the subject.
  subject = subject.replace(/:(?:not|has)\((?:[^()]|\([^()]*\))*\)/g, "");
  const classes = new Set();
  for (const match of subject.matchAll(/:(?:is|where)\(((?:[^()]|\([^()]*\))*)\)/g)) {
    for (const inner of splitTopLevel(match[1], [","])) {
      for (const name of subjectOf(inner)) classes.add(name);
    }
  }
  subject = subject.replace(/:(?:is|where)\((?:[^()]|\([^()]*\))*\)/g, "");
  for (const match of subject.matchAll(/\.([a-zA-Z][\w-]*)/g)) classes.add(match[1]);
  return classes;
}

/**
 * Classes that have a base rule: a selector whose only compound names the
 * class. A class that appears only as an ancestor (`.error-code code`) or only
 * in context (`.seed-round-row .field`) is not styled: that is how a merge
 * lost the base `.field` and `.error-code` rules unseen.
 */
export function subjectClasses(css) {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const styled = new Set();
  for (const match of clean.matchAll(/([^{};]+)\{/g)) {
    const prelude = match[1].trim();
    if (!prelude || prelude.startsWith("@") || /^(from|to|\d+%)/.test(prelude)) continue;
    for (const selector of splitTopLevel(prelude, [","])) {
      for (const name of subjectOf(selector)) styled.add(name);
    }
  }
  return styled;
}

/** Static class names in TSX className attributes. Template holes are skipped. */
export function tsxClassNames(source) {
  const names = [];
  for (const match of source.matchAll(/className=(?:"([^"]*)"|\{`([^`]*)`\})/g)) {
    const value = (match[1] ?? match[2] ?? "").replace(/\$\{[^}]*\}/g, " ");
    for (const name of value.split(/\s+/)) {
      if (/^[a-z][\w-]*$/.test(name) && !name.endsWith("--")) {
        names.push({ name, line: source.slice(0, match.index).split("\n").length });
      }
    }
  }
  return names;
}

// --------------------------------------------------------------- text-rhythm

/**
 * Collect vertically adjacent text and control pairs in the page. This runs in
 * the browser through page.evaluate, so it must not use outer variables.
 * Returns plain records; rhythmVerdicts() decides which ones fail.
 */
export function collectRhythmPairsInPage(rule) {
  const CONTROL =
    "button, a.button, input:not([type=hidden]), select, textarea, [role=switch], summary";
  const ignore = rule.ignore.join(", ");
  const dense = rule.dense.join(", ");
  const visible = (element) => {
    if (element.closest("[aria-hidden='true'], .visually-hidden")) return false;
    // A closed details skips its content. Chrome keeps the boxes, so check the
    // container rather than the computed display.
    if (element.closest("details:not([open])")) return false;
    const style = getComputedStyle(element);
    if (style.display === "none" || style.visibility === "hidden" || Number(style.opacity) === 0) {
      return false;
    }
    const rect = element.getBoundingClientRect();
    return rect.width > 1 && rect.height > 1;
  };
  const isInline = (element) => getComputedStyle(element).display === "inline";
  const hasOwnText = (element) =>
    [...element.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim());
  // An inline atom compares by its line box, so an inline label and a block
  // paragraph measure the same way.
  const box = (element) => {
    const rect = element.getBoundingClientRect();
    if (!isInline(element)) {
      return { top: rect.top, bottom: rect.bottom, left: rect.left, right: rect.right };
    }
    const block = element.parentElement;
    const lineHeight = Number.parseFloat(getComputedStyle(block).lineHeight) || rect.height;
    const half = Math.max(
      0,
      (lineHeight - Number.parseFloat(getComputedStyle(element).fontSize) * 1.2) / 2,
    );
    return { top: rect.top - half, bottom: rect.bottom + half, left: rect.left, right: rect.right };
  };
  const describe = (element) =>
    element.tagName.toLowerCase() +
    [...element.classList]
      .filter((name) => !/--/.test(name))
      .slice(0, 2)
      .map((name) => `.${name}`)
      .join("");
  const atoms = new Map();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const parent = node.parentElement;
    if (!parent || !node.textContent.trim()) continue;
    if (parent.closest("script, style, noscript, option") || parent.closest(ignore)) continue;
    let owner = parent.closest(CONTROL) ?? parent;
    while (
      isInline(owner) &&
      owner.parentElement &&
      !owner.matches(CONTROL) &&
      [...owner.parentElement.childNodes].some(
        (child) => child !== owner && child.nodeType === 3 && child.textContent.trim(),
      )
    ) {
      owner = owner.parentElement;
    }
    if (visible(owner)) atoms.set(owner, box(owner));
  }
  // Form fields are atoms; a button without visible text is chrome.
  for (const control of document.querySelectorAll("input:not([type=hidden]):not([type=checkbox]):not([type=radio]), select, textarea")) {
    if (!control.closest(ignore) && visible(control)) atoms.set(control, box(control));
  }
  for (const element of [...atoms.keys()]) {
    if (
      !element.matches(CONTROL) &&
      [...atoms.keys()].some((other) => other !== element && element.contains(other))
    ) {
      atoms.delete(element);
    }
  }
  // A label, legend, heading, term, or summary starts a group: it needs room
  // above it. Everything else continues the group above.
  const startsGroup = (element) =>
    element.matches(rule.groupStarts.join(", ")) ||
    (element.matches("strong, b") && getComputedStyle(element).display === "block");
  const layer = (element) => {
    const region = element.closest("header, main, aside, nav, footer, [role=dialog], [role=alertdialog]");
    for (let node = element; node; node = node.parentElement) {
      if (node === region) return node;
      const style = getComputedStyle(node);
      const position = style.position;
      if (position === "fixed" || position === "sticky" || node.matches("[role=dialog], [role=alertdialog]")) {
        return node;
      }
      // A popup is its own layer: an absolute box that the page stacks above
      // its content. Its text lies over the page and is never read with it.
      if (position === "absolute" && style.zIndex !== "auto") {
        return node;
      }
    }
    return document.body;
  };
  const clipped = (element, rect) => {
    for (let node = element.parentElement; node; node = node.parentElement) {
      if (getComputedStyle(node).overflowY !== "visible") {
        const clip = node.getBoundingClientRect();
        if (rect.top < clip.top - 1 || rect.bottom > clip.bottom + 1) return true;
      }
    }
    return false;
  };
  for (const [element, rect] of [...atoms]) {
    if (rect.top < 0 || clipped(element, rect)) atoms.delete(element);
  }
  const list = [...atoms].map(([element, rect], index) => ({
    element,
    rect,
    index,
    layer: layer(element),
    control: element.matches(CONTROL),
    title: startsGroup(element),
  }));
  const records = [];
  for (const a of list) {
    let best = null;
    for (const b of list) {
      if (a === b || a.layer !== b.layer) continue;
      const overlap = Math.min(a.rect.right, b.rect.right) - Math.max(a.rect.left, b.rect.left);
      const narrow = Math.min(a.rect.right - a.rect.left, b.rect.right - b.rect.left);
      if (overlap < Math.min(16, narrow * 0.25)) continue;
      const gap = b.rect.top - a.rect.bottom;
      if (gap < -1) continue;
      if (!best || gap < best.gap) best = { b, gap };
    }
    if (!best || best.gap > rule.maxReachPx) continue;
    const { b, gap } = best;
    if (a.control && b.control) continue;
    let common = a.element.parentElement;
    while (common && !common.contains(b.element)) common = common.parentElement;
    if (!common) continue;
    const atomsInCommon = list.filter((item) => common.contains(item.element)).length;
    let divider = null;
    const edges = (start, side) => {
      for (let node = start; node && node !== common; node = node.parentElement) {
        if (node.matches(CONTROL)) continue;
        const style = getComputedStyle(node);
        const rect = node.getBoundingClientRect();
        const width = Number.parseFloat(side === "top" ? style.borderTopWidth : style.borderBottomWidth);
        const kind = side === "top" ? style.borderTopStyle : style.borderBottomStyle;
        const edge = side === "top" ? rect.top : rect.bottom;
        // A rule line has no side borders. A box edge (a card, a bordered
        // box) is not a row divider: its padding is the inside space.
        const boxed =
          Number.parseFloat(style.borderLeftWidth) > 0 || Number.parseFloat(style.borderRightWidth) > 0;
        if (!boxed && width > 0 && kind !== "none" && edge >= a.rect.bottom - 1 && edge <= b.rect.top + 1) {
          divider = edge;
        }
      }
    };
    edges(b.element.parentElement, "top");
    edges(a.element.parentElement, "bottom");
    records.push({
      a: a.index,
      b: b.index,
      aDescribe: describe(a.element),
      bDescribe: describe(b.element),
      common: describe(common),
      gap: Math.round(gap * 10) / 10,
      atomsInCommon,
      dividerUp: divider === null ? null : Math.round((divider - a.rect.bottom) * 10) / 10,
      dividerDown: divider === null ? null : Math.round((b.rect.top - divider - 1) * 10) / 10,
      aControl: a.control,
      bControl: b.control,
      aTitle: a.title,
      bTitle: b.title,
      dense: Boolean(common.closest(dense)),
      prose:
        a.element.parentElement === b.element.parentElement &&
        a.element.tagName === b.element.tagName &&
        a.element.tagName === "P",
      aText: (a.element.textContent || a.element.getAttribute("aria-label") || "").trim().slice(0, 30),
      bText: (b.element.textContent || b.element.getAttribute("aria-label") || "").trim().slice(0, 30),
    });
  }
  return records;
}

/**
 * Decide which adjacent pairs break the text rhythm.
 * - pair: B continues A's group (help under a label, a control under its
 *   label, a subtitle under a heading): gap >= pairMinPx.
 * - group: B starts a new group (a label, legend, heading, term, or summary)
 *   and A does not: gap >= groupMinPx (denseMinPx in a dense list), or
 *   >= dividerSideMinPx on each side of a divider; and at least
 *   proximityRatio times the pair gap under B, so a label sits closer to its
 *   own control or help than to the group above.
 * - prose: <p> after <p> in one parent: gap >= proseMinPx.
 * Returns [{ kind, reason, record }].
 */
export function rhythmVerdicts(records, rule) {
  const kindOf = (record) => {
    if (record.bTitle && !record.aTitle) return "group";
    if (record.prose) return "prose";
    return "pair";
  };
  const next = new Map(records.map((record) => [record.a, record]));
  const failures = [];
  for (const record of records) {
    const kind = kindOf(record);
    if (kind === "pair") {
      if (record.gap < rule.pairMinPx) {
        failures.push({ kind, reason: `pair gap ${record.gap} < ${rule.pairMinPx}`, record });
      }
      continue;
    }
    if (kind === "prose") {
      if (record.gap < rule.proseMinPx) {
        failures.push({ kind, reason: `prose gap ${record.gap} < ${rule.proseMinPx}`, record });
      }
      continue;
    }
    if (record.dividerUp !== null) {
      const minimum = record.dense ? rule.denseMinPx : rule.dividerSideMinPx;
      // A control's own padding is its side of the divider.
      const sides = [
        record.aControl ? null : record.dividerUp,
        record.bControl ? null : record.dividerDown,
      ].filter((value) => value !== null);
      if (sides.length > 0 && Math.min(...sides) < minimum) {
        failures.push({
          kind: "divider",
          reason: `divider sides ${record.dividerUp}/${record.dividerDown} < ${minimum}`,
          record,
        });
      }
      continue;
    }
    const minimum = record.dense ? rule.denseMinPx : rule.groupMinPx;
    if (record.gap < minimum) {
      failures.push({ kind, reason: `group gap ${record.gap} < ${minimum}`, record });
      continue;
    }
    // Proximity applies to a tight stack under B: B to its own help or
    // control, closer than a group gap and without a divider.
    const following = next.get(record.b);
    if (
      !record.dense &&
      following &&
      kindOf(following) === "pair" &&
      !following.bTitle &&
      following.dividerUp === null &&
      following.gap < rule.groupMinPx &&
      record.gap < rule.proximityRatio * following.gap
    ) {
      failures.push({
        kind: "proximity",
        reason: `group gap ${record.gap} < ${rule.proximityRatio} x pair gap ${following.gap}`,
        record,
      });
    }
  }
  return failures;
}
