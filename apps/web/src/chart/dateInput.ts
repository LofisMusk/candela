// "Go to date": reads what people type. Dates are day first when written with dots,
// slashes or spaces (5.09.2020, 5/9/2020) and year first otherwise (2020-09-05). Times
// are UTC, like the chart's time axis.

const pad = (n: number) => String(n).padStart(2, "0");

/** `2020-09-05` for a typed date, or undefined if it is not a real calendar date. */
export function parseDate(text: string): string | undefined {
  const t = text.trim();
  const iso = /^(\d{4})[-./ ](\d{1,2})[-./ ](\d{1,2})$/.exec(t);
  const dmy = /^(\d{1,2})[-./ ](\d{1,2})[-./ ](\d{4})$/.exec(t);
  const parts = iso
    ? [iso[1], iso[2], iso[3]]
    : dmy
      ? [dmy[3], dmy[2], dmy[1]]
      : undefined;
  if (!parts) return undefined;
  const [y, m, d] = parts.map(Number) as [number, number, number];
  const date = new Date(Date.UTC(y, m - 1, d));
  // Date.UTC rolls 31.02 over to March.
  if (date.getUTCMonth() !== m - 1 || date.getUTCDate() !== d) return undefined;
  return `${y}-${pad(m)}-${pad(d)}`;
}

/** Minutes after midnight for `14`, `14:30` or `1430`; empty = midnight. */
export function parseTime(text: string): number | undefined {
  const t = text.trim();
  if (t === "") return 0;
  const m = /^(\d{1,2})(?:[:.]?(\d{2}))?$/.exec(t);
  if (!m) return undefined;
  const h = Number(m[1]);
  const min = Number(m[2] ?? 0);
  return h < 24 && min < 60 ? h * 60 + min : undefined;
}

/** UTC ms of a typed date and time, or undefined. */
export function parseDateTime(date: string, time: string): number | undefined {
  const d = parseDate(date);
  const t = parseTime(time);
  return d === undefined || t === undefined
    ? undefined
    : Date.parse(`${d}T00:00:00Z`) + t * 60_000;
}

/** `05.09.2020` and `14:30` (UTC), the forms the dialog starts with. */
export function formatDateTime(ms: number): { date: string; time: string } {
  const d = new Date(ms);
  return {
    date: `${pad(d.getUTCDate())}.${pad(d.getUTCMonth() + 1)}.${d.getUTCFullYear()}`,
    time: `${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}`,
  };
}
