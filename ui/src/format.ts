// The single date and time formatter for the host UI.
//
// Every date or time on a host screen goes through this module. The design
// gate forbids toLocale*String and Intl.DateTimeFormat anywhere else under
// ui/src. Times show without a zone suffix. The zone shows once, in the event
// facts or the status popover.

const formatters = new Map<string, Intl.DateTimeFormat>();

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
  return new Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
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

/** A calendar date: "27 Nov 2026". */
export function formatDate(epochSecs: number, zone?: string): string {
  const p = parts("date", epochSecs, zone, {
    day: "numeric",
    month: "short",
    year: "numeric",
  });
  return `${p.day} ${p.month} ${p.year}`;
}

/** A short day: "27 Nov". */
export function formatDay(epochSecs: number, zone?: string): string {
  const p = parts("day", epochSecs, zone, { day: "numeric", month: "short" });
  return `${p.day} ${p.month}`;
}

/** A relative time: "in 6h", "42 min ago", "in 3 d", or "now". */
export function formatRelative(
  epochSecs: number,
  now: number = Date.now() / 1000,
): string {
  const delta = Math.round(epochSecs - now);
  const size = Math.abs(delta);
  let amount: string;
  if (size < 60) {
    return "now";
  } else if (size < 3600) {
    amount = `${Math.round(size / 60)} min`;
  } else if (size < 48 * 3600) {
    amount = `${Math.round(size / 3600)}h`;
  } else {
    amount = `${Math.round(size / 86400)} d`;
  }
  return delta > 0 ? `in ${amount}` : `${amount} ago`;
}
