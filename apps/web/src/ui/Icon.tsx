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
  "layout-1": () => <rect x="4" y="5" width="16" height="14" rx="1" />,
  "layout-2v": () => (
    <>
      <rect x="4" y="5" width="16" height="14" rx="1" />
      <path d="M12 5v14" />
    </>
  ),
  "layout-2h": () => (
    <>
      <rect x="4" y="5" width="16" height="14" rx="1" />
      <path d="M4 12h16" />
    </>
  ),
  "layout-3": () => (
    <>
      <rect x="4" y="5" width="16" height="14" rx="1" />
      <path d="M12 5v14M12 12h8" />
    </>
  ),
  "layout-4": () => (
    <>
      <rect x="4" y="5" width="16" height="14" rx="1" />
      <path d="M12 5v14M4 12h16" />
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
  /** A price move with its retracement levels. */
  fib: () => <path d="M3.5 20L10 4M10 4h10.5M7.8 9.4h12.7M6 13.9h14.5M3.5 20h17" />,
  /** Five linked points (an XABCD pattern). */
  pattern: () => (
    <>
      <path d="M4.4 16.3L6.6 7.7M8.3 7.2l2.7 4.1M13 11.2l2.9-4.9M17.4 6.4l2.3 10.9" />
      <circle cx="4" cy="18" r="1.7" />
      <circle cx="7.2" cy="6" r="1.7" />
      <circle cx="12" cy="12.8" r="1.7" />
      <circle cx="16.9" cy="4.8" r="1.7" />
      <circle cx="20" cy="19" r="1.7" />
    </>
  ),
  rect: () => <rect x="4" y="6" width="16" height="12" rx="1" />,
  text: () => <path d="M5 6h14M12 6v13M9 19h6" />,
  /** Target zone above the entry, stop zone below. */
  position: () => (
    <>
      <rect x="4" y="3.5" width="16" height="10.5" rx="1" />
      <path
        d="M4 14h16v5.5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z"
        fill="currentColor"
        fill-opacity="0.3"
      />
      <path d="M12 11.2V6.8M9.7 8.9L12 6.6l2.3 2.3" />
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
      <path d="M4.5 3.5v8.7a7.5 7.5 0 0 0 15 0V3.5h-4.7v8.7a2.8 2.8 0 0 1-5.6 0V3.5z" />
      <path d="M4.5 3.5h4.7v4H4.5zM14.8 3.5h4.7v4h-4.7z" fill="currentColor" />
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
      <rect x="3.5" y="5" width="17" height="15.5" rx="1.5" />
      <path d="M3.5 9.5h17M8 3v4M16 3v4" />
      <path d="M8 13h0M12 13h0M16 13h0M8 16.8h0M12 16.8h0" stroke-width="2.2" />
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
  /** A ring-bound notebook. */
  book: () => (
    <>
      <rect x="5.5" y="3.5" width="14" height="17" rx="1.5" />
      <path d="M3.5 7.5h4M3.5 12h4M3.5 16.5h4" />
      <path d="M11 8h5M11 12h5M11 16h3" />
    </>
  ),
  message: () => (
    <>
      <path d="M5 4.5h14a1.5 1.5 0 0 1 1.5 1.5v9.5A1.5 1.5 0 0 1 19 17h-7l-4.5 3.5V17H5a1.5 1.5 0 0 1-1.5-1.5V6A1.5 1.5 0 0 1 5 4.5z" />
      <path d="M8 9h8M8 12.5h5" />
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
  /** Stay in drawing mode: the pencil draws again and again. */
  stay: () => (
    <>
      <path d="M3.5 13.5l1-3.8L12.2 2l2.8 2.8-7.7 7.7z" />
      <path d="M12.5 13.8a4.3 4.3 0 0 1 7.4 1.2M20.8 18.4a4.3 4.3 0 0 1-7.4 1.2" />
      <path d="M20.3 11.8l-.2 3.4-3.3-.5M13 21.4l.2-3.4 3.3.5" />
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
  step: () => <path d="M6.5 6v12l9-6zM18.5 6v12" />,
  "pick-bar": () => (
    <path d="M12 3v18M6 8v8M4.5 9.5h3v5h-3zM15.5 12h5M18 9.5l2.5 2.5-2.5 2.5" />
  ),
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
  /** Paper order ticket: a slip with a buy and a sell arrow. */
  ticket: () => (
    <>
      <path d="M4.5 3.5h15v17l-2.5-1.7-2.5 1.7-2.5-1.7-2.5 1.7L7 18.8l-2.5 1.7z" />
      <path d="M9 14V7.5M7 9.3l2-2 2 2M15 7.5V14M13 12.2l2 2 2-2" />
    </>
  ),
  buy: () => <path d="M6.5 17.5l11-11M9 6.5h8.5V15" />,
  sell: () => <path d="M6.5 6.5l11 11M17.5 9v8.5H9" />,
  up: () => <path d="M12 19V5M6.5 10.5L12 5l5.5 5.5" />,
  down: () => <path d="M12 5v14M6.5 13.5L12 19l5.5-5.5" />,
  copy: () => (
    <>
      <rect x="8.5" y="8.5" width="11.5" height="11.5" rx="1.5" />
      <path d="M15.5 8.5V5.5A1.5 1.5 0 0 0 14 4H5.5A1.5 1.5 0 0 0 4 5.5V14a1.5 1.5 0 0 0 1.5 1.5h3" />
    </>
  ),
  /** A heading above list rows. */
  section: () => (
    <>
      <path d="M4 5.5h9" stroke-width="2.4" />
      <path d="M4 11h16M4 15.5h16M4 20h16" />
    </>
  ),
  // Chart types (chart/look.ts).
  "ct-hollow": () => (
    <>
      <path d="M8 3.5v4M8 16v4.5M16 3.5v3M16 14v6.5" />
      <rect x="5.5" y="7.5" width="5" height="8.5" rx="0.5" />
      <rect x="13.5" y="6.5" width="5" height="7.5" rx="0.5" fill="currentColor" />
    </>
  ),
  "ct-bars": () => (
    <path d="M8 4v15M4.5 15.5H8M8 7.5h3.5M16.5 6v14M13 9.5h3.5M16.5 16H20" />
  ),
  "ct-high-low": () => (
    <>
      <rect x="4" y="9" width="4" height="10" rx="0.5" />
      <rect x="10" y="4.5" width="4" height="9" rx="0.5" />
      <rect x="16" y="7.5" width="4" height="9" rx="0.5" />
    </>
  ),
  "ct-columns": () => (
    <>
      <rect x="4" y="12" width="4" height="8" rx="0.5" />
      <rect x="10" y="8" width="4" height="12" rx="0.5" />
      <rect x="16" y="4" width="4" height="16" rx="0.5" />
    </>
  ),
  "ct-line": () => <path d="M3.5 17l5.5-7 4.5 4L20.5 6" />,
  "ct-markers": () => (
    <>
      <path d="M6 15.4L8.4 12M11.2 11.6l1.5 1.4M15.6 12.6l2.9-4.1" />
      <circle cx="5" cy="17" r="1.7" />
      <circle cx="9.7" cy="10.4" r="1.7" />
      <circle cx="14.3" cy="14.4" r="1.7" />
      <circle cx="19.4" cy="7" r="1.7" />
    </>
  ),
  "ct-step": () => <path d="M3.5 17.5H8v-6h5V15h4V6.5h3.5" />,
  "ct-area": () => (
    <>
      <path
        d="M3.5 16L9 9.5l4.5 3.5 7-8V20h-17z"
        fill="currentColor"
        fill-opacity="0.25"
        stroke="none"
      />
      <path d="M3.5 16L9 9.5l4.5 3.5 7-8" />
    </>
  ),
  "ct-baseline": () => (
    <>
      <path d="M3.5 12h17" stroke-dasharray="1.5 2.5" />
      <path d="M3.5 16.5C6 16.5 6.5 6 10 6s4 12 7 12 2.5-5 3.5-7" />
    </>
  ),
  "ct-heikin": () => (
    <>
      <path d="M5.5 11V7.5M12 7.5V4M18.5 17v3.5" />
      <rect x="3.5" y="11" width="4" height="8" rx="0.5" />
      <rect x="10" y="7.5" width="4" height="8" rx="0.5" />
      <rect x="16.5" y="9" width="4" height="8" rx="0.5" fill="currentColor" />
    </>
  ),
  "ct-renko": () => (
    <>
      <rect x="3.5" y="14.5" width="5.5" height="5" rx="0.5" />
      <rect x="9" y="9.5" width="5.5" height="5" rx="0.5" />
      <rect x="14.5" y="4.5" width="5.5" height="5" rx="0.5" />
    </>
  ),
  "ct-break": () => (
    <>
      <rect x="3.5" y="12.5" width="4" height="7" rx="0.5" />
      <rect x="9" y="4.5" width="4" height="8" rx="0.5" />
      <rect x="14.5" y="8.5" width="4" height="11" rx="0.5" fill="currentColor" />
    </>
  ),
  "ct-kagi": () => (
    <>
      <path d="M4 19.5V8h5.5v7.5H15" />
      <path d="M15 15.5V4.5h5V11" stroke-width="2.6" />
    </>
  ),
  "ct-pnf": () => (
    <>
      <path d="M4.5 4.5l5 5M9.5 4.5l-5 5M4.5 14l5 5M9.5 14l-5 5" />
      <circle cx="17" cy="11" r="2.6" />
      <circle cx="17" cy="18" r="2.6" />
    </>
  ),
  // ---- drawing tools and their style bar ----
  "d-arrow": () => (
    <>
      <path d="M4 20L19.5 4.5M11.5 4.5h8v8" />
    </>
  ),
  "d-info": () => (
    <>
      <path d="M5.4 18.6L13 11" />
      <circle cx="4.2" cy="19.8" r="1.7" />
      <path d="M14 3.5h6.5v7H14zM16 6h2.5M16 8.2h2.5" />
    </>
  ),
  "d-angle": () => (
    <>
      <path d="M4 19.5L17.5 5M4 19.5h16.5M13 19.5a9 9 0 0 0-2.9-6.6" />
    </>
  ),
  "d-cross": () => (
    <>
      <path d="M12 3v7.2M12 13.8V21M3 12h7.2M13.8 12H21" />
      <circle cx="12" cy="12" r="1.8" />
    </>
  ),
  "d-channel": () => (
    <>
      <path d="M3.5 14.5L16 4M8 20L20.5 9.5" />
      <path d="M5.8 17.2l12.4-10.4" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-flat": () => (
    <>
      <path d="M3.5 13.5L20.5 4M3.5 19.5h17" />
    </>
  ),
  "d-regression": () => (
    <>
      <path d="M3.5 17.5l17-9" />
      <path d="M3.5 12.5l17-9M3.5 22l17-9" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-fork": () => (
    <>
      <path d="M5.4 18.6L20.5 3.5M7 9.5L13 3.5M14.5 17l6-6M7.5 10l6.5 6.5" />
      <circle cx="4.2" cy="19.8" r="1.7" />
    </>
  ),
  "d-fork-schiff": () => (
    <>
      <path d="M8.5 15.5l12-12M7 9.5L13 3.5M14.5 17l6-6M7.5 10l6.5 6.5" />
      <path d="M4 20l3-10" stroke-dasharray="2 2.2" />
      <circle cx="4" cy="20" r="1.7" />
    </>
  ),
  "d-fork-mschiff": () => (
    <>
      <path d="M6 18L20.5 3.5M7 9.5L13 3.5M14.5 17l6-6M7.5 10l6.5 6.5" />
      <path d="M3.5 21v-7l3.5-4" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-fork-inside": () => (
    <>
      <path d="M10.8 13.2L20.5 3.5M7 9.5L13 3.5M14.5 17l6-6M7.5 10l6.5 6.5" />
      <path d="M4 20l7-7" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-long": () => (
    <>
      <path d="M4 13.5h16M4 4h16v9.5M4 4v9.5M12 11V6.8M9.8 8.8L12 6.6l2.2 2.2" />
      <path d="M4 13.5h16V20H4z" fill="currentColor" fill-opacity="0.3" />
    </>
  ),
  "d-short": () => (
    <>
      <path d="M4 10.5h16M4 20h16v-9.5M4 20v-9.5M12 13v4.2M9.8 15.2l2.2 2.2 2.2-2.2" />
      <path d="M4 4h16v6.5H4z" fill="currentColor" fill-opacity="0.3" />
    </>
  ),
  "d-fibext": () => (
    <>
      <path d="M3.5 20L8 11l3.5 5M11.5 16h9M11.5 10h9M11.5 4h9" />
    </>
  ),
  "d-fibch": () => (
    <>
      <path d="M3.5 11.5L14 3M5.5 15L18 5M8 18.5L20.5 8.5M11 21l9.5-7.5" />
    </>
  ),
  "d-fibtime": () => (
    <>
      <path d="M3.5 4v16M6.5 4v16M10.5 4v16M20.5 4v16M15 4v16" />
    </>
  ),
  "d-fibfan": () => (
    <>
      <path d="M4 20L20.5 4M4 20l16.5-9M4 20l16.5-4M4 20L13 4" />
    </>
  ),
  "d-fibcirc": () => (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <circle cx="12" cy="12" r="5" />
      <circle cx="12" cy="12" r="1.4" />
    </>
  ),
  "d-gannbox": () => (
    <>
      <path d="M4 4h16v16H4zM4 10h16M4 14h16M10 4v16M14 4v16" />
    </>
  ),
  "d-gannfan": () => (
    <>
      <path d="M4 20L20 4M4 20l16-8M4 20L12 4M4 20h16.5M4 20V3.5" />
    </>
  ),
  "d-ellipse": () => (
    <>
      <ellipse cx="12" cy="12" rx="9" ry="5.5" />
    </>
  ),
  "d-circle": () => (
    <>
      <circle cx="12" cy="12" r="8" />
      <circle cx="12" cy="12" r="1" />
    </>
  ),
  "d-triangle": () => (
    <>
      <path d="M12 4.5L20.5 19h-17z" />
    </>
  ),
  "d-rotrect": () => (
    <>
      <path d="M3.5 13.5L14.5 4l6 6.5-11 9.5z" />
    </>
  ),
  "d-path": () => (
    <>
      <path d="M3.5 18.5l5-9 5 6L20 5M14.8 5.4L20 5l.5 5.2" />
    </>
  ),
  "d-polyline": () => (
    <>
      <path d="M5.5 16.4l2.7-7M10.4 9l3.4 6.2M16 15.3l2.6-8.4" />
      <circle cx="4.8" cy="18" r="1.7" />
      <circle cx="9" cy="7.6" r="1.7" />
      <circle cx="14.8" cy="16.8" r="1.7" />
      <circle cx="19.2" cy="5.2" r="1.7" />
    </>
  ),
  "d-arc": () => (
    <>
      <path d="M4 17.5a8 9.5 0 0 1 16 0z" />
    </>
  ),
  "d-curve": () => (
    <>
      <path d="M5 18C6 8 12 5 18.4 6.8" />
      <circle cx="4.8" cy="19.8" r="1.7" />
      <circle cx="20" cy="7.4" r="1.7" />
    </>
  ),
  "d-brush": () => (
    <>
      <path d="M20.5 3.5c-4 1.6-8 5-10.2 8.6l2.2 2.2c3.6-2.2 6.8-6.6 8-10.8z" />
      <path d="M9 13.4c-2.6.2-3.2 2-3.4 3.6-.1 1.3-.9 2.2-2.1 2.7 3.2 1.4 7.6.6 7.8-3.8" />
    </>
  ),
  "d-marker": () => (
    <>
      <path d="M8 13.5L16.5 4l4 3.6-8.5 9.5zM8 13.5l-1.5 4 1.6 1.4 3.9-1.8" />
      <path d="M3.5 21h17" stroke-width="2.4" />
    </>
  ),
  "d-up": () => (
    <>
      <path d="M12 3.5l7 8h-4v9H9v-9H5z" />
    </>
  ),
  "d-down": () => (
    <>
      <path d="M12 20.5l7-8h-4v-9H9v9H5z" />
    </>
  ),
  "d-callout": () => (
    <>
      <path d="M8.5 4h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H12l-8.5 6.5L7.5 13V5a1 1 0 0 1 1-1zM11 7.5h6M11 10.5h4" />
    </>
  ),
  "d-price": () => (
    <>
      <path d="M4.5 5h15a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H15l-3 4.5L9 15H4.5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM7.5 10h9" />
    </>
  ),
  "d-note": () => (
    <>
      <path d="M12 21c-3.8-5-5.8-8-5.8-11.2a5.8 5.8 0 0 1 11.6 0C17.8 13 15.8 16 12 21z" />
      <circle cx="12" cy="9.8" r="2" />
    </>
  ),
  "d-daterange": () => (
    <>
      <path d="M4 4v16M20 4v16M4 12h16M16.5 8.5L20 12l-3.5 3.5" />
    </>
  ),
  "d-pricerange": () => (
    <>
      <path d="M4 4h16M4 20h16M12 20V4M8.5 7.5L12 4l3.5 3.5" />
    </>
  ),
  "d-dprange": () => (
    <>
      <path d="M4 4h16v16H4zM12 17V7M9.5 9.5L12 7l2.5 2.5M7 14.5h10" />
    </>
  ),
  "d-abcd": () => (
    <>
      <path d="M4 19l5.5-11 5 7.5L20 4.5" />
      <path d="M4 19l10.5-3.5M9.5 8L20 4.5" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-drives": () => (
    <>
      <path d="M3.5 20l3-6 2 3 4-8 2 3.5 5-9M19.5 3.5l1 4" />
    </>
  ),
  "d-hs": () => (
    <>
      <path d="M3 18l3.5-7L9 15.5l3.5-11 3 11L18 11l3 7" />
      <path d="M4 15.7h16" stroke-dasharray="2 2.2" />
    </>
  ),
  "d-tripat": () => (
    <>
      <path d="M3.5 4l17 8-17 8M4 18l3.5-12L12 15l3-5.5" />
    </>
  ),
  "d-wave5": () => (
    <>
      <path d="M3 20l4-8 2.5 4 4.5-11 2.5 5L21 3.5" />
    </>
  ),
  "d-wave3": () => (
    <>
      <path d="M4 5l5 10 4.5-6.5L20 20" />
      <circle cx="4" cy="5" r="1" />
    </>
  ),
  "d-zoomout": () => (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M20 20l-4.5-4.5M8.5 11h5" />
    </>
  ),
  "d-fill": () => (
    <>
      <path d="M4 13.5L12 5.5l7 7-6.5 6.5a1.5 1.5 0 0 1-2.1 0zM4 13.5h14M12 5.5L9.5 3" />
      <path d="M20.5 16.5c.8 1.2 1.2 2 1.2 2.6a1.2 1.2 0 0 1-2.4 0c0-.6.4-1.4 1.2-2.6z" />
    </>
  ),
  "d-levels": () => (
    <>
      <path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h9M17 18h3" />
      <circle cx="15" cy="6" r="1.8" />
      <circle cx="9" cy="12" r="1.8" />
      <circle cx="15" cy="18" r="1.8" />
    </>
  ),
  "d-labels": () => (
    <>
      <path d="M4 7.5h9l5.5 4.5-5.5 4.5H4zM7 12h5" />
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
