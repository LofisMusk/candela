/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";
import pwa from "./scripts/pwa-plugin";

// The API (candela-server) listens on :8080; /api and /healthz are proxied so
// the browser sees a single origin in dev and preview, like a same-origin
// deployment. CANDELA_API_PROXY points it at another server (e.g. a second
// local server on another port). To try a cross-origin server instead, run with
// VITE_SERVER_PICKER=1 and pick it in the "Server" field of the sign-in screen
// (or also set VITE_DEFAULT_SERVER_URL).
//
// GitHub Pages serves the app under /candela/: `pnpm build --base /candela/`
// (and `pnpm preview --base /candela/` to try it). Everything that knows paths
// (router, service worker, manifest) follows `base`.
const target = process.env.CANDELA_API_PROXY ?? "http://localhost:8080";
const proxy = {
  "/api": { target, changeOrigin: true, ws: true },
  "/healthz": { target, changeOrigin: true },
};

export default defineConfig({
  plugins: [solid(), pwa()],
  server: { proxy },
  // `pnpm build && pnpm preview` is the way to test the PWA (no service worker in dev).
  preview: { proxy },
  build: {
    target: "es2022",
  },
  test: {
    // vite-plugin-solid defaults to jsdom; the current tests are pure logic.
    environment: "node",
  },
});
