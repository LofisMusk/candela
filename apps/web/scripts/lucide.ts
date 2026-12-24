// Generates src/ui/lucide.ts (the Lucide shapes the app uses) and
// public/third-party-notices.txt (their licence, shipped with every build) from the
// official `lucide-static` package: `pnpm lucide`. Commit both files.
//
// Why not a dependency: `<Icon name>` picks icons by name, so a package of components
// would still need a table importing each one, with a component and its attributes per
// icon in the bundle, and 60 MB in every install. The app needs about 80 short strings.
//
// To add an icon, find it on https://lucide.dev/icons, add a line to `ICONS` and run
// the script. Take the icon that shows what the button does, not one that looks good.
// What Lucide does not have is drawn in src/ui/ownIcons.ts.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The version and its `dist.integrity` from the npm registry; change both together. */
export const LUCIDE_VERSION = "1.96.0";
const INTEGRITY =
  "sha512-xjj8LLed8VFbH0iG45D7SCUkA/kZbGWP0vCwsufIeZE2TaGMJ4b8yKMY6dguauvTaNpliK1ofjAfiIuHY0USzQ==";

/** Our name → Lucide's. */
export const ICONS = {
  // general
  search: "search",
  plus: "plus",
  "plus-circle": "circle-plus",
  close: "x",
  check: "check",
  chev: "chevron-down",
  back: "chevron-left",
  /** The next page or week, a row that opens a page. */
  next: "chevron-right",
  up: "arrow-up",
  down: "arrow-down",
  dots: "ellipsis",
  more: "menu",
  edit: "pencil",
  copy: "copy",
  trash: "trash",
  save: "save",
  download: "download",
  share: "share",
  link: "link",
  paste: "clipboard-paste",
  file: "file-up",
  code: "code",
  /** Make public: community scripts and libraries. */
  publish: "globe",
  info: "info",
  help: "circle-question-mark",
  refresh: "refresh-cw",
  /** Back to the start, as in "Reset chart view". */
  reset: "rotate-ccw",
  star: "star",
  lock: "lock",
  unlock: "lock-open",
  eye: "eye",
  "eye-off": "eye-off",
  "section-add": "list-plus",
  "move-into": "corner-down-right",

  // top toolbar and account menu
  candles: "chart-candlestick",
  fx: "square-function",
  /** Saved sets of indicators. */
  templates: "bookmark",
  "layout-2v": "columns-2",
  "layout-2h": "rows-2",
  "layout-4": "grid-2x2",
  /** Create an alert; `bell` is the list of alerts. */
  "bell-plus": "bell-plus",
  replay: "rewind",
  undo: "undo-2",
  redo: "redo-2",
  gear: "settings",
  sun: "sun",
  moon: "moon",
  full: "maximize",
  camera: "camera",
  /** Install the app on this device. */
  install: "monitor-down",
  logout: "log-out",
  offline: "wifi-off",

  // right rail and phone tabs
  /** The order ticket. */
  ticket: "circle-dollar-sign",
  bell: "bell",
  layers: "layers",
  /** The journal. */
  book: "notebook-pen",
  cal: "calendar-days",
  /** Go to a date. */
  "cal-search": "calendar-search",
  /** The notifications panel. */
  inbox: "inbox",
  chart: "chart-line",
  wallet: "wallet",
  buy: "trending-up",
  sell: "trending-down",

  // replay
  play: "play",
  pause: "pause",
  step: "step-forward",

  // drawing toolbar and style bar
  cursor: "mouse-pointer",
  /** The drawing tools as a whole (phones, unknown kinds). */
  draw: "pencil-line",
  ruler: "ruler",
  zoom: "zoom-in",
  "d-zoomout": "zoom-out",
  magnet: "magnet",
  /** Stay in drawing mode: the tool is pinned. */
  stay: "pin",
  /** The handle of the favorites bar, lying and standing. */
  grip: "grip-vertical",
  "grip-h": "grip-horizontal",
  /** Turn the favorites bar. */
  turn: "rotate-cw-square",
  "d-fill": "paint-bucket",
  "d-levels": "sliders-horizontal",
  "d-labels": "tags",
  /** A line that closes into a shape. */
  "d-closed": "pentagon",

  // chart types
  "ct-columns": "chart-column",
  "ct-line": "chart-line",
  "ct-area": "chart-area",

  // drawing tools
  "d-arrow": "move-up-right",
  "d-fibcirc": "target",
  "d-gannbox": "grid-3x3",
  "d-brush": "brush",
  "d-marker": "highlighter",
  "d-up": "arrow-big-up",
  "d-down": "arrow-big-down",
  rect: "rectangle-horizontal",
  "d-ellipse": "ellipse",
  "d-circle": "circle",
  "d-triangle": "triangle",
  "d-curve": "spline",
  text: "type",
  "d-note": "sticky-note",
  "d-callout": "message-square-text",
  "d-price": "tag",
} as const satisfies Record<string, string>;

type Shape = [tag: string, attributes: Record<string, string>];

const TAGS = new Set([
  "path",
  "circle",
  "ellipse",
  "rect",
  "line",
  "polyline",
  "polygon",
]);

/** The inside of an icon's `<svg>`. Refuses anything that is not a plain shape. */
export function markup(name: string, shapes: Shape[]): string {
  return shapes
    .map(([tag, attributes]) => {
      if (!TAGS.has(tag)) throw new Error(`${name}: unexpected <${tag}>`);
      const attrs = Object.entries(attributes)
        .filter(([key]) => key !== "key")
        .map(([key, value]) => {
          if (!/^[a-zA-Z-]+[12]?$/.test(key) || /^on/i.test(key) || /["<>&]/.test(value))
            throw new Error(`${name}: unexpected attribute ${key}`);
          return ` ${key}="${value}"`;
        });
      return `<${tag}${attrs.join("")}/>`;
    })
    .join("");
}

async function main() {
  const here = dirname(fileURLToPath(import.meta.url));
  const url = `https://registry.npmjs.org/lucide-static/-/lucide-static-${LUCIDE_VERSION}.tgz`;
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const archive = Buffer.from(await response.arrayBuffer());
  const integrity = `sha512-${createHash("sha512").update(archive).digest("base64")}`;
  if (integrity !== INTEGRITY) throw new Error(`integrity is ${integrity}`);

  const dir = mkdtempSync(join(tmpdir(), "lucide-"));
  try {
    writeFileSync(join(dir, "lucide.tgz"), archive);
    execFileSync(
      "tar",
      ["xzf", "lucide.tgz", "package/icon-nodes.json", "package/LICENSE"],
      {
        cwd: dir,
      },
    );
    const nodes = JSON.parse(
      readFileSync(join(dir, "package/icon-nodes.json"), "utf8"),
    ) as Record<string, Shape[]>;
    const licence = readFileSync(join(dir, "package/LICENSE"), "utf8").trim();

    const entries = Object.entries(ICONS).map(([ours, theirs]) => {
      const shapes = nodes[theirs];
      if (!shapes) throw new Error(`Lucide has no icon "${theirs}" (${ours})`);
      return `  /** ${theirs} */\n  "${ours}": '${markup(theirs, shapes)}',`;
    });
    const target = resolve(here, "../src/ui/lucide.ts");
    writeFileSync(
      target,
      `// Generated by scripts/lucide.ts (\`pnpm lucide\`) from lucide-static ${LUCIDE_VERSION}. Do not edit.
// Lucide is ISC licensed, some of its icons (from Feather) MIT:
// public/third-party-notices.txt.
export const LUCIDE = {
${entries.join("\n")}
} satisfies Record<string, string>;
`,
    );
    execFileSync("prettier", ["--write", target], { stdio: "inherit" });

    writeFileSync(
      resolve(here, "../public/third-party-notices.txt"),
      `Third-party notices for the Candela web app

================================================================================
Lucide ${LUCIDE_VERSION} (https://lucide.dev): icons
================================================================================

${licence}
`,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  await main();
