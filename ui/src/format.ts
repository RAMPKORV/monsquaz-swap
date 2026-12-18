// The single date and time formatter for the host UI.
//
// Every date or time on a host screen goes through this module. The design
// gate forbids toLocale*String and Intl.DateTimeFormat anywhere else under
// ui/src. Times show without a zone suffix. The zone shows once, in the event
// facts or the status popover.

const formatters = new Map<string, Intl.DateTimeFormat>();

let frozenNow: number | null = null;

/** Freeze "now" (epoch seconds). The demo build pins it to the fixture. */
export function setNow(epochSecs: number | null): void {
  frozenNow = epochSecs;
}

/** The current time in epoch seconds. */
export function nowSecs(): number {
  return frozenNow ?? Date.now() / 1000;
}

function formatter(
  key: string,
  zone: string | undefined,
  options: Intl.DateTimeFormatOptions,
): Intl.DateTimeFormat {
  const id = `${key}|${zone ?? ""}`;
  let cached = formatters.get(id);
  if (!cached) {
    cached = new Intl.DateTimeFormat("en-GB", { ...options, timeZone: zone });
    formatters.set(id, cached);
  }
  return cached;
}

function parts(
  key: string,
  epochSecs: number,
  zone: string | undefined,
  options: Intl.DateTimeFormatOptions,
): Record<string, string> {
  const result: Record<string, string> = {};
  for (const part of formatter(key, zone, options).formatToParts(
    new Date(epochSecs * 1000),
  )) {
    result[part.type] = part.value;
  }
  return result;
}

/** The IANA zone of this computer, for example "Europe/Stockholm". */
export function localZone(): string {
  const zone = new Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  // WebKit reports "Etc/UTC"; people know it as "UTC".
  return zone === "Etc/UTC" ? "UTC" : zone;
}

/** An instant: "Fri 27 Nov · 18:00". */
export function formatInstant(epochSecs: number, zone?: string): string {
  const p = parts("instant", epochSecs, zone, {
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });
  return `${p.weekday} ${p.day} ${p.month} · ${p.hour}:${p.minute}`;
}

/** A dated instant for records that can be old, such as backups: "27 Nov 2026 · 18:00". */
export function formatStamp(epochSecs: number, zone?: string): string {
  const p = parts("stamp", epochSecs, zone, {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });
  return `${p.day} ${p.month} ${p.year} · ${p.hour}:${p.minute}`;
}

/** A calendar date: "27 Nov 2026". */
export function formatDate(epochSecs: number, zone?: string): string {
  const p = parts("date", epochSecs, zone, {
    day: "numeric",
    month: "short",
    year: "numeric",
  });
  return `${p.day} ${p.month} ${p.year}`;
}

/** A weekday and day: "Sat 19 Dec". */
export function formatWeekdayDay(epochSecs: number, zone?: string): string {
  const p = parts("weekday-day", epochSecs, zone, {
    weekday: "short",
    day: "numeric",
    month: "short",
  });
  return `${p.weekday} ${p.day} ${p.month}`;
}

/** A short day: "27 Nov". */
export function formatDay(epochSecs: number, zone?: string): string {
  const p = parts("day", epochSecs, zone, { day: "numeric", month: "short" });
  return `${p.day} ${p.month}`;
}

/**
 * Audit prose writes a round as words: "R3" and "R01" become "Round 3" and
 * "Round 1". The planner grid keeps its compact code, R01..RN.
 */
export function roundWords(text: string): string {
  return text.replace(
    /\bR(\d{1,2})\b/g,
    (_match, round: string) => `Round ${Number(round)}`,
  );
}

/** A length of time without direction: "42 min", "6h", "3h 30m", or "3 d". */
export function formatDuration(seconds: number): string {
  const size = Math.abs(seconds);
  if (size < 60) {
    return "now";
  }
  if (size < 3600) {
    const minutes = Math.round(size / 60);
    // 59m 40s is the next hour, not "60 min".
    return minutes >= 60 ? "1h" : `${minutes} min`;
  }
  if (size < 48 * 3600) {
    // MSW-285: a deadline decision must not read "in 4h" at 3h 30m. Round
    // once in minutes, so 59m 40s rolls into the next hour, never "3h 60m".
    const total = Math.round(size / 60);
    const hours = Math.floor(total / 60);
    const minutes = total % 60;
    return minutes === 0 ? `${hours}h` : `${hours}h ${minutes}m`;
  }
  return `${Math.round(size / 86400)} d`;
}

/** A relative time: "in 6h", "42 min ago", "in 3 d", or "now". */
export function formatRelative(
  epochSecs: number,
  now: number = nowSecs(),
): string {
  const delta = Math.round(epochSecs - now);
  if (Math.abs(delta) < 60) {
    return "now";
  }
  const amount = formatDuration(delta);
  return delta > 0 ? `in ${amount}` : `${amount} ago`;
}

/**
 * A queue time that carries its direction: "due in 4h" or "waiting 2h".
 * A bare "4h" beside "2h ago" makes the host read the wrong tense.
 */
export function formatWaiting(
  epochSecs: number,
  now: number = nowSecs(),
): string {
  const delta = epochSecs - now;
  // formatDuration says "now" below a minute, which would read "due in now".
  if (Math.abs(delta) < 60) {
    return "due now";
  }
  return delta > 0
    ? `due in ${formatDuration(delta)}`
    : `waiting ${formatDuration(-delta)}`;
}

function zoneOffsetSecs(epochSecs: number, zone: string | undefined): number {
  const p = parts("offset", epochSecs, zone, {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  });
  const asUtc = Date.UTC(
    Number(p.year),
    Number(p.month) - 1,
    Number(p.day),
    Number(p.hour),
    Number(p.minute),
    Number(p.second),
  );
  return Math.round(asUtc / 1000 - epochSecs);
}

/**
 * Parse a datetime-local value ("2026-11-27T18:00") as wall time in the
 * event zone, not the computer zone. Returns UTC seconds, or NaN.
 */
export function parseZonedInput(value: string, zone?: string): number {
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(value);
  if (!match) {
    return Number.NaN;
  }
  const [, year, month, day, hour, minute] = match.map(Number);
  const wall = Date.UTC(year!, month! - 1, day!, hour!, minute!) / 1000;
  let guess = wall - zoneOffsetSecs(wall, zone);
  guess = wall - zoneOffsetSecs(guess, zone);
  return guess;
}

/** Format UTC seconds as a datetime-local value in the event zone. */
export function toZonedInput(epochSecs: number, zone?: string): string {
  const p = parts("input", epochSecs, zone, {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });
  return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}`;
}

/** A date and time field value in the app format: "27 Nov 2026 · 19:35". */
export function formatZonedField(epochSecs: number, zone?: string): string {
  return formatStamp(epochSecs, zone);
}

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

export type ZonedFieldResult =
  | { ok: true; epoch: number }
  | { ok: false; reason: "format" | "gap" };

/**
 * Read a typed date and time as a wall time in the event zone. Accepts the
 * app format ("27 Nov 2026 · 19:35", "27 November 2026 19:35") and ISO
 * ("2026-11-27 19:35"). A time that a spring clock change skips is a "gap";
 * an autumn repeated time reads as the first of the two.
 */
export function parseZonedField(text: string, zone?: string): ZonedFieldResult {
  const value = text.trim().replace(/\s+/g, " ");
  let year: number;
  let month: number;
  let day: number;
  let hour: number;
  let minute: number;
  const named = /^(\d{1,2}) ([a-z]+)\.? (\d{4})(?: ?[·,] ?| )(\d{1,2}):(\d{2})$/i.exec(value);
  const iso = /^(\d{4})-(\d{2})-(\d{2})[ T](\d{1,2}):(\d{2})$/.exec(value);
  if (named) {
    const index = MONTHS.indexOf(named[2]!.slice(0, 3).toLowerCase());
    const fullName = new Intl.DateTimeFormat("en", { month: "long", timeZone: "UTC" })
      .format(new Date(Date.UTC(2000, index, 1)))
      .toLowerCase();
    if (index < 0 || !fullName.startsWith(named[2]!.toLowerCase())) {
      return { ok: false, reason: "format" };
    }
    [day, month, year, hour, minute] = [Number(named[1]), index + 1, Number(named[3]), Number(named[4]), Number(named[5])];
  } else if (iso) {
    [year, month, day, hour, minute] = iso.slice(1).map(Number) as [number, number, number, number, number];
  } else {
    return { ok: false, reason: "format" };
  }
  const calendar = new Date(Date.UTC(year, month - 1, day));
  if (
    month < 1 ||
    month > 12 ||
    calendar.getUTCDate() !== day ||
    calendar.getUTCMonth() !== month - 1 ||
    hour > 23 ||
    minute > 59
  ) {
    return { ok: false, reason: "format" };
  }
  const pad = (n: number) => String(n).padStart(2, "0");
  const wanted = `${year}-${pad(month)}-${pad(day)}T${pad(hour)}:${pad(minute)}`;
  const wall = Date.UTC(year, month - 1, day, hour, minute) / 1000;
  // The two offsets around the wall time cover a clock change on that day.
  const candidates = [
    wall - zoneOffsetSecs(wall - 43_200, zone),
    wall - zoneOffsetSecs(wall + 43_200, zone),
  ]
    .filter((epoch) => toZonedInput(epoch, zone) === wanted)
    .sort((a, b) => a - b);
  return candidates.length === 0
    ? { ok: false, reason: "gap" }
    : { ok: true, epoch: candidates[0]! };
}

/** The UTC seconds of a typed field value, or NaN when it cannot be read. */
export function zonedEpoch(text: string, zone?: string): number {
  const result = parseZonedField(text, zone);
  return result.ok ? result.epoch : Number.NaN;
}
