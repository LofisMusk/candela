// Keeps the theme-color metas (browser chrome, Android status bar) in step with
// a theme the user forced in the app. The metas and their per-scheme colours
// come from the design tokens (scripts/pwa-plugin.ts injects them).
import { createEffect, createRoot } from "solid-js";
import { themePref } from "../state/workspace";

export function syncThemeColor(): void {
  createRoot(() => {
    createEffect(() => {
      const pref = themePref();
      for (const meta of document.querySelectorAll<HTMLMetaElement>(
        'meta[name="theme-color"][data-dark]',
      )) {
        const scheme =
          pref === "system" ? (meta.media.includes("light") ? "light" : "dark") : pref;
        const colour = meta.dataset[scheme];
        if (colour) meta.content = colour;
      }
    });
  });
}
