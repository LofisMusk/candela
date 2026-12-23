// The commit hashes shown as the app's version. Pure; tested in commit.test.ts.

/** Hash of a build made without one (`vite dev`, a local `pnpm build`). */
export const DEV = "dev";

const COMMIT_URL = "https://github.com/LofisMusk/candela/commit/";

/** A git commit: 7 to 40 hexadecimal characters. Anything else is unknown (null). */
export function parseCommit(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const hash = raw.trim().toLowerCase();
  return /^[0-9a-f]{7,40}$/.test(hash) ? hash : null;
}

/** Whether two hashes name the same commit; one may be a shortened form. */
export const sameCommit = (a: string, b: string): boolean =>
  a.startsWith(b) || b.startsWith(a);

export const shortCommit = (commit: string | null): string => commit?.slice(0, 7) ?? DEV;

export const commitUrl = (commit: string): string => COMMIT_URL + commit;

export interface VersionPart {
  /** Which half this is; none when one hash speaks for both. */
  of?: "web" | "server";
  commit: string | null;
}

/**
 * What to show: the web app's commit, and the server's next to it only when the
 * server reports another one. An unknown server commit (older or unreachable
 * server) says nothing, so only the web app's is shown.
 */
export function versionParts(web: string | null, server: string | null): VersionPart[] {
  if (!server || (web && sameCommit(web, server))) return [{ commit: web }];
  return [
    { of: "web", commit: web },
    { of: "server", commit: server },
  ];
}

/** The commit this web app was built from (`VITE_COMMIT`), null in local builds. */
export const WEB_COMMIT: string | null = parseCommit(import.meta.env.VITE_COMMIT);
