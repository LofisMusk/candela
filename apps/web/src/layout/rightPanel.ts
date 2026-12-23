// The right panel of the desktop layout: which one shows, whether it is open and how wide
// it is, kept per device in localStorage. DesktopShell holds the live state.

export const RIGHT_PANEL_KEY = "candela.right-panel.v1";

export const RIGHT_PANELS = [
  "watchlist",
  "order",
  "alerts",
  "objects",
  "calendar",
  "notifications",
  "help",
] as const;
export type RightPanel = (typeof RIGHT_PANELS)[number];

export interface RightPanelPrefs {
  /** The open panel, or the one that was open last. */
  panel: RightPanel;
  open: boolean;
  /** The width the user picked; the style sheet narrows it in small windows. */
  width: number;
}

const DEFAULT: Readonly<RightPanelPrefs> = {
  panel: "watchlist",
  open: true,
  width: 330,
};

/** The watchlist's four columns need the minimum. */
export const clampWidth = (w: number) => Math.round(Math.min(Math.max(w, 320), 600));

/** Reads the stored value; whatever is missing or invalid gets its default. */
export function parseRightPanel(raw: string | null | undefined): RightPanelPrefs {
  let v: Partial<Record<keyof RightPanelPrefs, unknown>> | null;
  try {
    v = JSON.parse(raw ?? "null") as typeof v;
  } catch {
    v = null;
  }
  return {
    panel: RIGHT_PANELS.find((p) => p === v?.panel) ?? DEFAULT.panel,
    open: typeof v?.open === "boolean" ? v.open : DEFAULT.open,
    width: typeof v?.width === "number" ? clampWidth(v.width) : DEFAULT.width,
  };
}

export function loadRightPanel(): RightPanelPrefs {
  try {
    return parseRightPanel(localStorage.getItem(RIGHT_PANEL_KEY));
  } catch {
    return { ...DEFAULT };
  }
}

export function saveRightPanel(p: RightPanelPrefs): void {
  try {
    localStorage.setItem(RIGHT_PANEL_KEY, JSON.stringify(p));
  } catch {
    // Private mode or full storage: it lasts until the reload.
  }
}
