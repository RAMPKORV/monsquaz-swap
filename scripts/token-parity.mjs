// Theme token-name parity.
//
// Every theme must declare the same custom-property names, so a token added to
// one theme can never silently fall back to another theme's value. Values may
// differ; names must not.
//
// `:root` is the default (dark) theme block. A name that intentionally exists
// in one theme only needs an entry in tokenParityExemptions with a reason and a
// date. A stale exemption fails: the exempted theme declares the name, or no
// theme declares it.

const themeBlock =
  /(:root|\[data-theme=(?:"|')?([a-z][a-z0-9-]*)(?:"|')?\])\s*\{([^{}]*)\}/g;
const declaration = /(--[a-z0-9-]+)\s*:/g;
const date = /^\d{4}-\d{2}-\d{2}$/;
const requiredThemes = ["dark", "light"];

// The host has two themes. A token that is the same on both themes is declared
// once in :root. Changing one of these values to a per-theme value means
// removing its exemption.
export const tokenParityExemptions = [
  {
    theme: "light",
    date: "2026-11-30",
    expires: "2027-11-30",
    reason:
      "Theme-independent base token. One :root declaration applies to both themes.",
    tokens: [
      "--font-sans",
      "--font-mono",
      "--text-xs",
      "--text-sm",
      "--text-md",
      "--text-lg",
      "--text-xl",
      "--text-2xl",
      "--text-3xl",
      "--text-4xl",
      "--space-1",
      "--space-2",
      "--space-3",
      "--space-4",
      "--space-5",
      "--space-6",
      "--space-7",
      "--space-8",
      "--radius-sm",
      "--radius-md",
      "--radius-pill",
      "--content-max",
      "--tracking-normal",
      "--tracking-wide",
      "--tracking-eyebrow",
      "--weight-regular",
      "--weight-medium",
      "--weight-semibold",
      "--weight-bold",
      "--weight-black",
      "--border-hairline",
      "--border-thin",
      "--border-strong",
      "--z-raised",
      "--z-dropdown",
      "--z-modal",
      "--z-top",
    ],
  },
  {
    theme: "light",
    date: "2026-11-30",
    expires: "2027-11-30",
    reason:
      "Brand mark shades and danger ink read the same on both themes, so light inherits the :root value.",
    tokens: [
      "--brand-pink",
      "--brand-pink-shade",
      "--brand-green-shade",
      "--danger-ink",
    ],
  },
];

/**
 * Read the custom-property names of every theme block in one stylesheet.
 * `:root` is the default theme and is called `dark`.
 * Returns [{ theme, token, file, line }].
 */
export function themeTokenDeclarations(css, file = "styles.css") {
  const declarations = [];
  for (const block of css.matchAll(themeBlock)) {
    const theme = block[2] ?? "dark";
    const bodyStart = block.index + block[0].indexOf("{") + 1;
    for (const match of block[3].matchAll(declaration)) {
      declarations.push({
        theme,
        token: match[1],
        file,
        line: css.slice(0, bodyStart + match.index).split("\n").length,
      });
    }
  }
  return declarations;
}

/**
 * Find every token name that one theme declares and another theme lacks, plus
 * every stale or expired exemption. A missing theme block is one finding.
 * Returns [{ rule, key, token, theme, message }].
 */
export function tokenParityFindings(
  declarations,
  exemptions = [],
  today = new Date().toISOString().slice(0, 10),
) {
  const findings = [];
  const byTheme = new Map();
  const first = new Map();
  for (const item of declarations) {
    if (!byTheme.has(item.theme)) {
      byTheme.set(item.theme, new Set());
    }
    byTheme.get(item.theme).add(item.token);
    const key = `${item.theme}|${item.token}`;
    if (!first.has(key)) {
      first.set(key, item);
    }
  }
  const allTokens = new Set(declarations.map((item) => item.token));
  const themes = [...new Set([...requiredThemes, ...byTheme.keys()])];

  for (const theme of themes) {
    if (!byTheme.has(theme)) {
      findings.push({
        rule: "token-parity",
        key: `${theme}|theme-block`,
        token: null,
        theme,
        message: `no token block declares the ${theme} theme; every theme must declare its tokens`,
      });
    }
  }

  const exempt = new Map();
  for (const entry of exemptions) {
    const valid =
      typeof entry.theme === "string" &&
      Array.isArray(entry.tokens) &&
      entry.tokens.length > 0 &&
      typeof entry.reason === "string" &&
      entry.reason.length > 0 &&
      date.test(entry.date ?? "") &&
      (entry.expires === undefined || date.test(entry.expires));
    if (!valid) {
      findings.push({
        rule: "token-parity",
        key: `${entry.theme ?? "?"}|malformed-exemption`,
        token: null,
        theme: entry.theme ?? "?",
        message:
          "an exemption needs a theme, a token list, a reason, a dated start, and an optional dated expiry",
      });
      continue;
    }
    if (!themes.includes(entry.theme)) {
      findings.push({
        rule: "token-parity",
        key: `${entry.theme}|unknown-theme`,
        token: null,
        theme: entry.theme,
        message: `an exemption names the ${entry.theme} theme, but no such theme exists`,
      });
    }
    for (const token of entry.tokens) {
      exempt.set(`${entry.theme}|${token}`, entry);
      if (byTheme.get(entry.theme)?.has(token)) {
        findings.push({
          rule: "token-parity",
          key: `${entry.theme}|${token}|stale`,
          token,
          theme: entry.theme,
          message: `${token} is exempted from the ${entry.theme} theme, but that theme declares it; remove the exemption`,
        });
      } else if (!allTokens.has(token)) {
        findings.push({
          rule: "token-parity",
          key: `${entry.theme}|${token}|stale`,
          token,
          theme: entry.theme,
          message: `${token} is exempted from the ${entry.theme} theme, but no theme declares it; remove the exemption`,
        });
      }
    }
  }

  for (const theme of themes) {
    const names = byTheme.get(theme);
    if (!names) {
      continue;
    }
    for (const token of [...allTokens].sort()) {
      if (names.has(token)) {
        continue;
      }
      const entry = exempt.get(`${theme}|${token}`);
      if (entry) {
        if (entry.expires && entry.expires < today) {
          findings.push({
            rule: "token-parity",
            key: `${theme}|${token}|expired`,
            token,
            theme,
            message: `the ${theme} exemption for ${token} expired on ${entry.expires}; declare the token or renew the exemption`,
          });
        } else {
          continue;
        }
      }
      const where = [...first.entries()]
        .filter(([key, item]) => item.token === token && item.theme !== theme)
        .map(([, item]) => item)[0];
      findings.push({
        rule: "token-parity",
        key: `${theme}|${token}|missing`,
        token,
        theme,
        message: `${where ? `${where.file}:${where.line} ` : ""}${token} is missing in the ${theme} theme`,
      });
    }
  }
  return findings;
}
