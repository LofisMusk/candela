// The undo and redo shortcuts, for both shells. Text fields and the Pine editor keep
// their own undo, and nothing changes behind an open dialog or the settings.
import { onCleanup, onMount } from "solid-js";
import { hasOwnUndo, isShortcut } from "../shortcuts/keymap";
import { redo, undo } from "./store";

const COVERED = '[aria-modal="true"], .ms-scrim, .ls-shell[inert]';

export function useHistoryKeys(): void {
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const run = isShortcut("undo", e) ? undo : isShortcut("redo", e) ? redo : undefined;
      if (!run || e.defaultPrevented) return;
      if (hasOwnUndo(e.target as HTMLElement | null)) return;
      if (document.querySelector(COVERED)) return;
      e.preventDefault();
      run();
    };
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  });
}
