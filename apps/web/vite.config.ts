/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

// The API (candela-server) listens on :8080; everything under /api is proxied
// so the browser sees a single origin in dev, exactly like in production.
export default defineConfig({
  plugins: [solid()],
  server: {
    proxy: {
      "/api": {
        target: "http://localhost:8080",
        changeOrigin: true,
        ws: true,
      },
    },
  },
  build: {
    target: "es2022",
  },
  test: {
    // vite-plugin-solid defaults to jsdom; the current tests are pure logic.
    environment: "node",
  },
});
