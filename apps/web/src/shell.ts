// The desktop apps (docs/architecture.md "Desktop apps") show this app in the system's web
// view and put `window.candelaShell` into the page before it runs. Without it this is a
// browser, and what the shell would do falls back to what a browser can.
import { APP_BASE, withBase } from "./basePath";

export interface CandelaShell {
  /** The bridge's message format; this app speaks version 1. */
  readonly version: number;
  /** "macos", "windows" or "linux". */
  readonly platform: string;
  post(message: { v: 1; type: string; [field: string]: unknown }): void;
}

/** The desktop app around this page, if there is one. */
export function desktopShell(): CandelaShell | undefined {
  const s = (globalThis as { candelaShell?: Partial<CandelaShell> }).candelaShell;
  return s &&
    typeof s.post === "function" &&
    typeof s.version === "number" &&
    s.version >= 1
    ? (s as CandelaShell)
    : undefined;
}

/**
 * Opens `path` (an app path such as "/?layout=x", under the app's base) in a new window:
 * a window of the desktop app, or in a browser a new tab or window.
 */
export function openAppWindow(path: string): void {
  const shell = desktopShell();
  if (shell) shell.post({ v: 1, type: "openWindow", path });
  else globalThis.open(withBase(path, APP_BASE), "_blank");
}
