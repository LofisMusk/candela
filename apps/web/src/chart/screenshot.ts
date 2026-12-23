// Screenshot of the chart (Alt+S): the canvas as it is, with a line below it that says
// what and when it was. Everything happens in the browser; nothing is uploaded.
import { createSignal } from "solid-js";
import { splitSymbol, timeframeLabel } from "../market/format";
import { symbol, timeframe } from "../state/workspace";
import type { MountedChart } from "./engine";
import { formatDateTime } from "./dateInput";
import { showNotice } from "./notice";
import { replay } from "./replay";
import { chartTitle } from "./title";

/** Height, side padding and font size of the caption (CSS px). */
const CAPTION = { height: 26, pad: 10, font: 12 };
const FAILED = "The chart could not be captured. Try again.";

const [mounted, setMounted] = createSignal<MountedChart>();

/** The chart screenshots are taken of. Returns the unbind. */
export function bindScreenshots(chart: MountedChart): () => void {
  setMounted(() => chart);
  return () => {
    if (mounted() === chart) setMounted(undefined);
  };
}
export const canCapture = () => mounted() !== undefined;

/** `BTCUSDT_1h_2026-12-22_18-44.png`, safe on every file system. */
export function screenshotName(ticker: string, tf: string, now: number): string {
  const stamp = new Date(now).toISOString().slice(0, 16).replace("T", "_");
  return `${ticker}_${timeframeLabel(tf)}_${stamp}`.replace(/[^\w.-]+/g, "-") + ".png";
}

/** `22.12.2026 18:44 UTC`. */
export function screenshotTime(now: number): string {
  const { date, time } = formatDateTime(now);
  return `${date} ${time} UTC`;
}

/** Shortens `text` until `fits` accepts it. */
export function ellipsize(text: string, fits: (text: string) => boolean): string {
  if (fits(text)) return text;
  for (let n = text.length - 1; n > 0; n--) {
    const cut = `${text.slice(0, n).trimEnd()}…`;
    if (fits(cut)) return cut;
  }
  return "";
}

/** Puts the caption under the copied chart. */
function withCaption(chart: HTMLCanvasElement, now: number): HTMLCanvasElement {
  const scale = devicePixelRatio;
  const height = Math.round(CAPTION.height * scale);
  const out = document.createElement("canvas");
  out.width = chart.width;
  out.height = chart.height + height;
  const g = out.getContext("2d");
  if (!g) return chart;
  const style = getComputedStyle(document.body);
  const color = (name: string) => style.getPropertyValue(name).trim();
  g.fillStyle = color("--c-bg-panel");
  g.fillRect(0, 0, out.width, out.height);
  g.drawImage(chart, 0, 0);
  g.fillStyle = color("--c-border");
  g.fillRect(0, chart.height, out.width, Math.max(1, Math.floor(scale)));

  const pad = CAPTION.pad * scale;
  const middle = chart.height + height / 2;
  g.font = `${CAPTION.font * scale}px ${style.fontFamily}`;
  g.textBaseline = "middle";
  g.fillStyle = color("--c-text-secondary");
  g.textAlign = "right";
  const right = `${screenshotTime(now)} · Candela`;
  g.fillText(right, out.width - pad, middle);
  const room = out.width - 3 * pad - g.measureText(right).width;
  g.textAlign = "left";
  g.fillStyle = color("--c-text-primary");
  g.fillText(
    ellipsize(chartTitle(), (t) => g.measureText(t).width <= room),
    pad,
    middle,
  );
  return out;
}

interface Shot {
  name: string;
  png: Promise<Blob>;
}

/** The picture is taken at once; only packing it as PNG takes a moment. */
function capture(): Shot | undefined {
  const chart = mounted()?.capture();
  if (!chart) {
    showNotice(FAILED);
    return undefined;
  }
  const now = Date.now();
  // During a replay the chart shows an earlier time.
  const image = withCaption(chart, replay.time() ?? now);
  return {
    name: screenshotName(splitSymbol(symbol()).ticker, timeframe(), now),
    png: new Promise((resolve, reject) =>
      image.toBlob(
        (blob) => (blob ? resolve(blob) : reject(new Error("no image"))),
        "image/png",
      ),
    ),
  };
}

export async function downloadScreenshot(): Promise<void> {
  const shot = capture();
  if (!shot) return;
  try {
    const url = URL.createObjectURL(await shot.png);
    const a = document.createElement("a");
    a.href = url;
    a.download = shot.name;
    a.click();
    // The browser may still be reading it.
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  } catch {
    showNotice(FAILED);
  }
}

/** Browsers offer the image clipboard on secure pages only (HTTPS or localhost). */
export const canCopyImage = () =>
  typeof ClipboardItem !== "undefined" && !!navigator.clipboard?.write;

export async function copyScreenshot(): Promise<void> {
  const shot = capture();
  if (!shot) return;
  try {
    // The promise goes in as it is: Safari only allows the copy during the click.
    await navigator.clipboard.write([new ClipboardItem({ "image/png": shot.png })]);
    showNotice("Chart image copied.");
  } catch {
    showNotice("The browser did not allow copying the image. Download it instead.");
  }
}

/** Whether the system share sheet takes images. */
export function canShareImage(): boolean {
  try {
    const probe = new File([], "chart.png", { type: "image/png" });
    return !!navigator.share && !!navigator.canShare?.({ files: [probe] });
  } catch {
    return false;
  }
}

export async function shareScreenshot(): Promise<void> {
  const shot = capture();
  if (!shot) return;
  try {
    const file = new File([await shot.png], shot.name, { type: "image/png" });
    await navigator.share({ files: [file] });
  } catch (err) {
    // The user closed the sheet.
    if (err instanceof DOMException && err.name === "AbortError") return;
    showNotice("The image could not be shared. Download it instead.");
  }
}
