// Range buttons under the chart ("1D" … "All"): each picks a timeframe and how far
// back to show. Every range fits in one history request (at most ~2000 bars).

export interface ChartRange {
  label: string;
  /** Pine timeframe to switch to. */
  timeframe: string;
  /** Start of the range for `now` (UTC ms); `null` = everything loaded. */
  since(now: number): number | null;
}

const DAY = 86_400_000;

const daysBack = (n: number) => (now: number) => now - n * DAY;

const monthsBack = (n: number) => (now: number) => {
  const d = new Date(now);
  d.setUTCMonth(d.getUTCMonth() - n);
  return d.getTime();
};

export const RANGES: readonly ChartRange[] = [
  { label: "1D", timeframe: "1", since: daysBack(1) },
  { label: "5D", timeframe: "5", since: daysBack(5) },
  { label: "1M", timeframe: "60", since: monthsBack(1) },
  { label: "3M", timeframe: "240", since: monthsBack(3) },
  { label: "6M", timeframe: "240", since: monthsBack(6) },
  {
    label: "YTD",
    timeframe: "1D",
    since: (now) => Date.UTC(new Date(now).getUTCFullYear(), 0, 1),
  },
  { label: "1Y", timeframe: "1D", since: monthsBack(12) },
  { label: "5Y", timeframe: "1W", since: monthsBack(60) },
  { label: "All", timeframe: "1W", since: () => null },
];

export const findRange = (label: string) => RANGES.find((r) => r.label === label);
