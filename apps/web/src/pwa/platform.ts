// Platform checks for the install flow. Pure functions over what the browser
// reports, so they can be tested without a browser.

export interface PlatformInfo {
  userAgent: string;
  platform: string;
  maxTouchPoints: number;
  /** `navigator.standalone` (iOS only): launched from the home screen. */
  iosStandalone?: boolean;
  /** `matchMedia("(display-mode: standalone)")` (all browsers). */
  displayStandalone: boolean;
}

export function readPlatform(): PlatformInfo {
  const nav = navigator as Navigator & { standalone?: boolean };
  return {
    userAgent: nav.userAgent,
    platform: nav.platform,
    maxTouchPoints: nav.maxTouchPoints,
    iosStandalone: nav.standalone,
    displayStandalone:
      window.matchMedia("(display-mode: standalone)").matches ||
      window.matchMedia("(display-mode: fullscreen)").matches,
  };
}

/**
 * iPhone, iPod or iPad (iPadOS reports itself as a Mac with touch). An Android user
 * agent always wins over the iPad heuristic: device emulators report a Mac platform
 * with touch points and an Android UA.
 */
export function isIos(p: PlatformInfo): boolean {
  if (/Android/i.test(p.userAgent)) return false;
  return (
    /iPhone|iPad|iPod/.test(p.userAgent) ||
    (p.platform === "MacIntel" && p.maxTouchPoints > 1)
  );
}

/**
 * Safari itself, not Chrome/Firefox/Edge/Opera for iOS or an in-app web view
 * (those lack the "Safari/" token or add their own).
 */
export function isIosSafari(p: PlatformInfo): boolean {
  return (
    isIos(p) &&
    /Safari\//.test(p.userAgent) &&
    !/CriOS|FxiOS|EdgiOS|OPiOS|GSA\/|DuckDuckGo|YaBrowser/.test(p.userAgent)
  );
}

/** Running as an installed app (home screen or desktop window). */
export function isStandalone(p: PlatformInfo): boolean {
  return p.iosStandalone === true || p.displayStandalone;
}

/**
 * The iOS "Add to Home Screen" hint: Safari on iOS has no install prompt event,
 * so we explain the Share menu once. Never inside the installed app.
 */
export function shouldShowIosHint(p: PlatformInfo, dismissed: boolean): boolean {
  return !dismissed && isIosSafari(p) && !isStandalone(p);
}
