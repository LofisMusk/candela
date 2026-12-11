/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";
import pwa from "./scripts/pwa-plugin";

// The API (candela-server) listens on :8080; everything under /api is proxied
// so the browser sees a single origin in dev and preview, exactly like in
// production. CANDELA_API_PROXY points it at another server (e.g. a second
// local server on another port).
const proxy = {
  "/api": {
    target: process.env.CANDELA_API_PROXY ?? "http://localhost:8080",
    changeOrigin: true,
    ws: true,
  },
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
