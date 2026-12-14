// Vite plugin for the PWA: web app manifest, theme-color meta tags and the
// service worker, all derived from the build so nothing is maintained by hand.
//
// - The manifest and the theme colours come from docs/design-tokens.json.
// - src/sw/sw.ts is bundled separately (its own small Vite build, IIFE) after the
//   app bundle exists, with the precache list and a content hash of everything
//   in it compiled in. Any change to any shipped file changes sw.js, which is
//   what makes the browser see a new version.
// - Whatever the bundle contains is precached, so the WASM chart engine is
//   included when `pnpm wasm` was run and simply absent when it was not.
// - Everything follows Vite's `base` ("/" or "/candela/" for GitHub Pages): the
//   manifest's id, start_url, scope and icons, the precache paths and the
//   worker's shell. Every build also gets `404.html` (a copy of index.html), so
//   GitHub Pages answers deep links with the app, at "/" (custom domain) or a
//   subpath; candela-server ignores it.
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin, type ResolvedConfig } from "vite";

const here = dirname(fileURLToPath(import.meta.url));
const tokensPath = resolve(here, "../../../docs/design-tokens.json");
const swEntry = resolve(here, "../src/sw/sw.ts");

interface Tokens {
  color: Record<string, { dark: string; light: string }>;
}

function colours() {
  const t = JSON.parse(readFileSync(tokensPath, "utf8")) as Tokens;
  const pick = (key: string) => {
    const c = t.color[key];
    if (!c) throw new Error(`design token ${key} missing`);
    return c;
  };
  return { toolbar: pick("bg.toolbar"), panel: pick("bg.panel") };
}

/** The manifest for an app served at `base` ("/" or "/candela/"). */
export function manifest(base = "/") {
  const c = colours();
  const at = (path: string) => `${base}${path}`;
  return {
    id: base,
    name: "Candela",
    short_name: "Candela",
    description: "Charts and paper trading",
    lang: "en",
    dir: "ltr",
    start_url: base,
    scope: base,
    display: "standalone",
    // Portrait for the tabbed layout; landscape shows the chart full screen.
    orientation: "any",
    // The app starts dark (light follows the system once the page has loaded).
    theme_color: c.toolbar.dark,
    background_color: c.panel.dark,
    categories: ["finance"],
    icons: [
      {
        src: at("icons/icon-192.png"),
        sizes: "192x192",
        type: "image/png",
        purpose: "any",
      },
      {
        src: at("icons/icon-512.png"),
        sizes: "512x512",
        type: "image/png",
        purpose: "any",
      },
      {
        src: at("icons/icon-maskable-512.png"),
        sizes: "512x512",
        type: "image/png",
        purpose: "maskable",
      },
    ],
  };
}

/** Files the service worker must never precache. */
const skip = (file: string) =>
  file === "sw.js" || file === "404.html" || file.endsWith(".map");

function listFiles(dir: string): string[] {
  let entries: string[];
  try {
    entries = readdirSync(dir);
  } catch {
    return [];
  }
  return entries.flatMap((name) => {
    const full = join(dir, name);
    return statSync(full).isDirectory() ? listFiles(full) : [full];
  });
}

export default function pwa(): Plugin {
  let config: ResolvedConfig;
  return {
    name: "candela-pwa",
    enforce: "post",
    configResolved(c) {
      config = c;
    },

    // The manifest in dev too, so the <link> does not 404 (no service worker in dev).
    configureServer(server) {
      server.middlewares.use(`${config.base}manifest.webmanifest`, (_req, res) => {
        res.setHeader("Content-Type", "application/manifest+json");
        res.end(JSON.stringify(manifest(config.base), null, 2));
      });
    },

    transformIndexHtml() {
      const c = colours();
      // The manifest is generated, so Vite does not add the base to its URL itself.
      const link = {
        tag: "link",
        attrs: { rel: "manifest", href: `${config.base}manifest.webmanifest` },
        injectTo: "head-prepend" as const,
      };
      // Both schemes; src/pwa/themeColor.ts rewrites them when the user forces a theme.
      const metas = (["dark", "light"] as const).map((scheme) => ({
        tag: "meta",
        attrs: {
          name: "theme-color",
          media: `(prefers-color-scheme: ${scheme})`,
          content: c.toolbar[scheme],
          "data-dark": c.toolbar.dark,
          "data-light": c.toolbar.light,
        },
        injectTo: "head" as const,
      }));
      return [link, ...metas];
    },

    generateBundle: {
      order: "post",
      async handler(_options, bundle) {
        this.emitFile({
          type: "asset",
          fileName: "manifest.webmanifest",
          source: JSON.stringify(manifest(config.base), null, 2),
        });

        // GitHub Pages serves 404.html for unknown paths: with the app in it,
        // deep links (/settings, /candela/reset-password#token=…) and hard
        // reloads start the app, whose router reads the real URL.
        const index = bundle["index.html"];
        if (index?.type === "asset") {
          this.emitFile({ type: "asset", fileName: "404.html", source: index.source });
        }

        // Everything that ships: the bundle (now including the manifest) plus public/.
        const files = new Map<string, string | Uint8Array>();
        for (const [name, out] of Object.entries(bundle)) {
          if (!skip(name)) files.set(name, out.type === "chunk" ? out.code : out.source);
        }
        for (const full of listFiles(config.publicDir)) {
          const name = relative(config.publicDir, full).split(sep).join("/");
          if (!skip(name)) files.set(name, readFileSync(full));
        }
        const names = [...files.keys()].sort();
        const hash = createHash("sha256");
        for (const name of names) hash.update(name).update("\0").update(files.get(name)!);
        const version = hash.digest("hex").slice(0, 12);

        const result = await build({
          configFile: false,
          logLevel: "warn",
          root: config.root,
          define: {
            __PRECACHE__: JSON.stringify(names.map((n) => `${config.base}${n}`)),
            __VERSION__: JSON.stringify(version),
            __BASE__: JSON.stringify(config.base),
          },
          build: {
            write: false,
            target: "es2022",
            minify: config.build.minify !== false,
            lib: {
              entry: swEntry,
              formats: ["iife"],
              name: "candelaServiceWorker",
              fileName: () => "sw.js",
            },
          },
        });
        const output = Array.isArray(result) ? result[0] : result;
        const chunk =
          output && "output" in output
            ? output.output.find((o) => o.type === "chunk")
            : undefined;
        if (!chunk) throw new Error("service worker build produced no chunk");
        this.emitFile({ type: "asset", fileName: "sw.js", source: chunk.code });
        config.logger.info(
          `pwa: sw.js version ${version}, ${names.length} files precached` +
            (names.some((n) => n.endsWith(".wasm")) ? " (with chart engine)" : ""),
        );
      },
    },
  };
}
