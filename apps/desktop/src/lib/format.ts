const UNITS = ["KiB", "MiB", "GiB", "TiB", "PiB"] as const;

/** One order for everyone, because 03/04 is a different day in different countries. */
const DATE = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });
const DATE_TIME = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short" });
const TIME = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });

/**
 * Formats a byte count the way `reclaimfs volumes` prints it, for example `1.5 GiB`. Sizes that stand
 * together, as on an axis, can all have the unit of one of them, `unitOf`.
 */
export function formatBytes(bytes: number, unitOf = bytes): string {
  if (unitOf < 1024) return `${String(bytes)} B`;

  let size = unitOf / 1024;
  let divisor = 1024;
  let unit: string = UNITS[0];
  for (const larger of UNITS.slice(1)) {
    // Compare after rounding, so that the output never says 1024.0 KiB.
    if (Number(size.toFixed(1)) < 1024) break;
    size /= 1024;
    divisor *= 1024;
    unit = larger;
  }
  return `${(bytes / divisor).toFixed(1)} ${unit}`;
}

/** Formats a share of a whole. Only nothing reads as 0%, and only everything reads as 100%. */
export function formatShare(part: number, whole: number): string {
  if (part === 0) return "0%";
  const percent = (part / whole) * 100;
  if (percent < 1) return "<1%";
  if (percent > 99 && percent < 100) return ">99%";
  return `${percent.toFixed(0)}%`;
}

/** Formats a size that is a lower limit if something below could not be read. */
export function formatSize(bytes: number, complete: boolean): string {
  return `${complete ? "" : "at least "}${formatBytes(bytes)}`;
}

/** Formats by how much a size has changed, for example `+1.5 GiB` or `−300.0 MiB`. */
export function formatDifference(bytes: number): string {
  if (bytes === 0) return "no change";
  return `${bytes > 0 ? "+" : "−"}${formatBytes(Math.abs(bytes))}`;
}

/** Formats a whole number with thousands separators. */
export function formatCount(count: number): string {
  return count.toLocaleString("en-US");
}

/** Formats a number of things, for example `1 file` or `1,234 files`. */
export function formatQuantity(count: number, noun: string): string {
  return `${formatCount(count)} ${noun}${count === 1 ? "" : "s"}`;
}

/** Formats how long something took, in words. */
export function formatDuration(milliseconds: number): string {
  if (milliseconds < 1000) return "less than a second";
  const tenths = Math.round(milliseconds / 100);
  if (tenths < 100) return tenths === 10 ? "1 second" : `${(tenths / 10).toFixed(1)} seconds`;
  const seconds = Math.round(milliseconds / 1000);
  if (seconds < 60) return formatQuantity(seconds, "second");
  const rest = seconds % 60;
  const minutes = formatQuantity((seconds - rest) / 60, "minute");
  return rest === 0 ? minutes : `${minutes} ${formatQuantity(rest, "second")}`;
}

/** Formats a time in Unix seconds as a date, for example `22 Dec 2026`. */
export function formatDate(seconds: number): string {
  return DATE.format(new Date(seconds * 1000));
}

/** Formats a moment with its time of day, for example `22 Dec 2026, 14:05`. */
export function formatDateTime(date: Date): string {
  return DATE_TIME.format(date);
}

/** Formats a time of day to the second, for example `14:05:09`. */
export function formatTime(date: Date): string {
  return TIME.format(date);
}

/** The last part of a path, for example `web-app`. Only `/` has none and stays as it is. */
export function lastPart(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1) || path;
}

/**
 * Control characters, and characters that take no space, break the line or turn the text around. The two
 * joiners (U+200C and U+200D) are not among them, because several scripts and emoji need them.
 */
const MISLEADING =
  /[\p{Cc}\u{61c}\u{200b}\u{200e}\u{200f}\u{2028}-\u{202e}\u{2060}\u{2066}-\u{2069}\u{feff}]/gu;

/** Shows the characters of a name that would hide what it is, as `\\u{202e}`. The terminal does the same. */
export function visible(name: string): string {
  return name.replace(MISLEADING, (character) => {
    const code = character.codePointAt(0) ?? 0;
    return `\\u{${code.toString(16)}}`;
  });
}
