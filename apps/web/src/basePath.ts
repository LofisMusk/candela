// Where the app is served: "/" (candela-server, dev) or a subpath such as
// "/candela/" (GitHub Pages, built with `--base /candela/`). Pure helpers,
// tested in basePath.test.ts; the app passes `import.meta.env.BASE_URL`.

/** "/candela/" → "/candela"; "/" → "" (the router's `base`). */
export function routerBase(base: string): string {
  return base.replace(/\/+$/, "");
}

/**
 * A full pathname (as in `location.pathname`) without the base, i.e. the path
 * the router and `navigate()` expect. Paths outside the base come back as-is.
 */
export function stripBase(pathname: string, base: string): string {
  const prefix = routerBase(base);
  if (!prefix) return pathname;
  if (pathname === prefix) return "/";
  return pathname.startsWith(`${prefix}/`) ? pathname.slice(prefix.length) : pathname;
}

/** An app path ("/settings", "sw.js") as a URL path under the base. */
export function withBase(path: string, base: string): string {
  return `${routerBase(base)}/${path.replace(/^\/+/, "")}`;
}

/** The app's base for this build. */
export const APP_BASE: string = import.meta.env.BASE_URL;
