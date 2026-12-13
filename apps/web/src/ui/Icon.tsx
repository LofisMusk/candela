// Candela's own line icons: 24 px grid, 1.5 px stroke, drawn for this project
// (docs/design.md: one consistent set, never copied from other products).
// Each entry is a function: a Solid JSX element is a real DOM node and can only
// be in one place, so every icon instance needs its own nodes.
import type { JSX } from "solid-js";
import "./icon.css";

const PATHS = {
  search: () => (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M20 20l-4.5-4.5" />
    </>
  ),
  plus: () => <path d="M12 5v14M5 12h14" />,
  "plus-circle": () => (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 8.5v7M8.5 12h7" />
    </>
  ),
  chev: () => <path d="M7 10l5 5 5-5" />,
  close: () => <path d="M6 6l12 12M18 6L6 18" />,
  candles: () => (
    <>
      <path d="M8 4v3M8 15v5M16 4v5M16 17v3" />
      <rect x="5.5" y="7" width="5" height="8" rx="0.5" />
      <rect x="13.5" y="9" width="5" height="8" rx="0.5" />
    </>
  ),
  fx: () => (
    <>
      <path d="M4 18c3 0 3-2 4-7s1-7 4-7" />
      <path d="M5 11h6" />
      <path d="M14 11l6 7M20 11l-6 7" />
    </>
  ),
  grid: () => (
    <>
      <rect x="4" y="4" width="6" height="6" rx="1" />
      <rect x="14" y="4" width="6" height="6" rx="1" />
      <rect x="4" y="14" width="6" height="6" rx="1" />
      <rect x="14" y="14" width="6" height="6" rx="1" />
    </>
  ),
  bell: () => (
    <>
      <path d="M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15z" />
      <path d="M10 20.5h4" />
    </>
  ),
  replay: () => <path d="M11 7l-6 5 6 5zM19 7l-6 5 6 5z" />,
  undo: () => (
    <>
      <path d="M9 8L5 12l4 4" />
      <path d="M5 12h9a5 5 0 0 1 0 10h-2" />
    </>
  ),
  redo: () => (
    <>
      <path d="M15 8l4 4-4 4" />
      <path d="M19 12h-9a5 5 0 0 0 0 10h2" />
    </>
  ),
  gear: () => (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 3v2.5M12 18.5V21M3 12h2.5M18.5 12H21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M5.6 18.4l1.8-1.8M16.6 7.4l1.8-1.8" />
    </>
  ),
  full: () => <path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />,
  camera: () => (
    <>
      <rect x="3.5" y="7" width="17" height="12" rx="1.5" />
      <path d="M9 7l1.5-2.5h3L15 7" />
      <circle cx="12" cy="13" r="3.2" />
    </>
  ),
  cross: () => <path d="M12 3v7M12 14v7M3 12h7M14 12h7" />,
  trend: () => (
    <>
      <path d="M6 18L18 6" />
      <circle cx="5" cy="19" r="1.8" />
      <circle cx="19" cy="5" r="1.8" />
    </>
  ),
  fib: () => (
    <>
      <path d="M3 5h18M3 10h18M3 14h18M3 19h18" />
      <path d="M6 19L18 5" stroke-dasharray="2 2" />
    </>
  ),
  pattern: () => <path d="M3 17l4-8 4 5 4-9 6 12" />,
  rect: () => <rect x="4" y="6" width="16" height="12" rx="1" />,
  text: () => <path d="M5 6h14M12 6v13M9 19h6" />,
  position: () => (
    <>
      <path d="M4 12h16" />
      <rect x="4" y="5" width="16" height="7" rx="0.5" />
      <path d="M4 12v6h16v-6" />
    </>
  ),
  ruler: () => (
    <>
      <path d="M3 16L16 3l5 5L8 21z" />
      <path d="M7 12l2 2M10 9l2 2M13 6l2 2" />
    </>
  ),
  zoom: () => (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M20 20l-4.5-4.5M11 8.5v5M8.5 11h5" />
    </>
  ),
  magnet: () => (
    <>
      <path d="M6 4v8a6 6 0 0 0 12 0V4h-4v8a2 2 0 0 1-4 0V4z" />
      <path d="M6 8h4M14 8h4" />
    </>
  ),
  lock: () => (
    <>
      <rect x="5" y="11" width="14" height="9" rx="1.5" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3" />
    </>
  ),
  eye: () => (
    <>
      <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
      <circle cx="12" cy="12" r="2.8" />
    </>
  ),
  trash: () => <path d="M4 7h16M9 7V4.5h6V7M6.5 7l1 13h9l1-13" />,
  cal: () => (
    <>
      <rect x="4" y="5.5" width="16" height="14" rx="1.5" />
      <path d="M4 10h16M8 3.5v4M16 3.5v4" />
    </>
  ),
  dots: () => (
    <>
      <circle cx="6" cy="12" r="1" />
      <circle cx="12" cy="12" r="1" />
      <circle cx="18" cy="12" r="1" />
    </>
  ),
  list: () => (
    <>
      <path d="M9 6h11M9 12h11M9 18h11" />
      <circle cx="4.5" cy="6" r=".8" />
      <circle cx="4.5" cy="12" r=".8" />
      <circle cx="4.5" cy="18" r=".8" />
    </>
  ),
  layers: () => (
    <>
      <path d="M12 4l9 5-9 5-9-5z" />
      <path d="M3 14l9 5 9-5" />
    </>
  ),
  book: () => (
    <>
      <path d="M5 4.5h11a3 3 0 0 1 3 3V20H8a3 3 0 0 1-3-3z" />
      <path d="M5 17a3 3 0 0 1 3-3h11M9 8.5h6" />
    </>
  ),
  inbox: () => (
    <>
      <path d="M4 13l2.5-8h11L20 13v6H4z" />
      <path d="M4 13h5l1 2h4l1-2h5" />
    </>
  ),
  help: () => (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .8-1 1.5v.4M12 16.8v.2" />
    </>
  ),
  chart: () => (
    <>
      <path d="M4 4v16h16" />
      <path d="M7 15l4-4 3 3 5-6" />
    </>
  ),
  wallet: () => (
    <>
      <rect x="3.5" y="6" width="17" height="13" rx="1.5" />
      <path d="M3.5 10h17M15.5 14.5h2" />
    </>
  ),
  more: () => <path d="M4 7h16M4 12h16M4 17h16" />,
  sun: () => (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4" />
    </>
  ),
  moon: () => <path d="M19 14.5A7.5 7.5 0 0 1 9.5 5a7.5 7.5 0 1 0 9.5 9.5z" />,
  logout: () => (
    <>
      <path d="M14 4.5H6.5a1.5 1.5 0 0 0-1.5 1.5v12a1.5 1.5 0 0 0 1.5 1.5H14" />
      <path d="M10 12h10M16.5 8.5L20 12l-3.5 3.5" />
    </>
  ),
  cursor: () => <path d="M6.5 3.5l11 9-5 .8 3 6.2-2.2 1-3-6.3-3.8 3.4z" />,
  ray: () => (
    <>
      <path d="M6.3 17.7L21 3" />
      <circle cx="5" cy="19" r="1.8" />
    </>
  ),
  extline: () => (
    <>
      <path d="M2.5 21.5l19-19" />
      <circle cx="9" cy="15" r="1.8" />
      <circle cx="15" cy="9" r="1.8" />
    </>
  ),
  hline: () => (
    <>
      <path d="M3 12h7.2M13.8 12H21" />
      <circle cx="12" cy="12" r="1.8" />
    </>
  ),
  hray: () => (
    <>
      <path d="M8.8 12H21" />
      <circle cx="7" cy="12" r="1.8" />
    </>
  ),
  vline: () => (
    <>
      <path d="M12 3v7.2M12 13.8V21" />
      <circle cx="12" cy="12" r="1.8" />
    </>
  ),
  pencil: () => (
    <>
      <path d="M4.5 19.5l1-4L16 5l3 3L8.5 18.5z" />
      <path d="M14 7l3 3" />
    </>
  ),
  /** Stay in drawing mode: a pencil that stays down. */
  stay: () => (
    <>
      <path d="M4.5 15.5l1-4L14 3l3 3-8.5 8.5z" />
      <path d="M4 20.5h16" />
    </>
  ),
  unlock: () => (
    <>
      <rect x="5" y="11" width="14" height="9" rx="1.5" />
      <path d="M8 11V8a4 4 0 0 1 7.6-1.7" />
    </>
  ),
  "eye-off": () => (
    <>
      <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
      <circle cx="12" cy="12" r="2.8" />
      <path d="M4 4l16 16" />
    </>
  ),
  /** Small corner marker on toolbar buttons that open a flyout. */
  corner: () => <path d="M20 15v5h-5z" fill="currentColor" stroke="none" />,
  edit: () => (
    <>
      <path d="M4.5 19.5l1-4L16 5l3 3L8.5 18.5z" />
    </>
  ),
  check: () => <path d="M5 12.5l4.5 4.5L19 7.5" />,
  pause: () => <path d="M9 6.5v11M15 6.5v11" />,
  play: () => <path d="M8 5.5v13l10-6.5z" />,
  refresh: () => (
    <>
      <path d="M19.5 11a7.5 7.5 0 1 0-2 5.5" />
      <path d="M20 4.5V10h-5.5" />
    </>
  ),
  star: () => (
    <path d="M12 4l2.4 5 5.4.6-4 3.7 1.1 5.4L12 16l-4.9 2.7 1.1-5.4-4-3.7 5.4-.6z" />
  ),
  flask: () => (
    <>
      <path d="M9.5 3.5h5M10.5 3.5v6L5 19a1 1 0 0 0 .9 1.5h12.2A1 1 0 0 0 19 19l-5.5-9.5v-6" />
      <path d="M7.5 15h9" />
    </>
  ),
  back: () => <path d="M15 5l-7 7 7 7" />,
  install: () => (
    <>
      <path d="M12 4v11M7.5 10.5L12 15l4.5-4.5" />
      <path d="M4.5 15.5v3a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-3" />
    </>
  ),
  /** The system share action (iOS: Share, then Add to Home Screen). */
  share: () => (
    <>
      <path d="M12 3.5v11M8.5 7L12 3.5 15.5 7" />
      <path d="M9 10H6.5v10h11V10H15" />
    </>
  ),
  offline: () => (
    <>
      <path d="M2.5 9a14 14 0 0 1 4.2-2.6M10 5.6A14 14 0 0 1 21.5 9" />
      <path d="M5.5 12.5a9 9 0 0 1 4-2.2M14.5 10.4a9 9 0 0 1 4 2.1" />
      <path d="M9 16a4.5 4.5 0 0 1 6 0M12 19.5h0" />
      <path d="M4 4l16 16" />
    </>
  ),
} satisfies Record<string, () => JSX.Element>;

export type IconName = keyof typeof PATHS;

export default function Icon(props: { name: IconName; size?: number; class?: string }) {
  return (
    <svg
      class={`icon ${props.class ?? ""}`}
      viewBox="0 0 24 24"
      width={props.size ?? 18}
      height={props.size ?? 18}
      aria-hidden="true"
    >
      {PATHS[props.name]()}
    </svg>
  );
}
