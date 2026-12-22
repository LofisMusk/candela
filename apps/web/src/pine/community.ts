// Community scripts: indicators and strategies published to everyone on this
// server (docs/api-scripts.md "Community scripts"). This module browses them,
// puts them on the chart, publishes the user's own and watches for newer
// versions of the ones on the chart. A chart indicator keeps the source it was
// added with; only `updateFromCommunity` (a click) replaces it.
import { createEffect, createResource, createRoot, createSignal, on } from "solid-js";
import { errorText, isApiError } from "../api/errors";
import type { CommunityScript, CommunityScriptSummary } from "../api/types";
import { currentUser } from "../auth/session";
import { communityIds, newerVersion, refOf, type LatestVersions } from "./communityModel";
import { ensureLibraries } from "./libraries";
import {
  getCommunityScript,
  getPublication,
  listCommunityScripts,
  publishScript,
  unpublishScript,
} from "./scriptsApi";
import type { IndicatorRef } from "./storage";
import {
  addChartIndicator,
  chartIndicators,
  flushScripts,
  pineEngine,
  saveScript,
  scriptSyncState,
  scriptsProblem,
  takeCommunityVersion,
  uniqueScriptName,
} from "./store";

/** Look for newer versions at most this often when the app comes back. */
const CHECK_EVERY_MS = 10 * 60_000;
const SEARCH_DEBOUNCE_MS = 250;
const PAGE = 30;

// ---- newer versions of what is on the chart ----

const [latest, setLatest] = createSignal<LatestVersions>({});
let checkedAt = 0;

/** Remembers versions seen in any answer of the server. */
function noteVersions(scripts: CommunityScriptSummary[]) {
  if (scripts.length)
    setLatest((l) => ({
      ...l,
      ...Object.fromEntries(scripts.map((s) => [s.id, s.version])),
    }));
}

async function checkVersions() {
  const ids = communityIds(chartIndicators());
  if (!currentUser() || ids.length === 0) return;
  checkedAt = Date.now();
  try {
    // Scripts missing from the answer were unpublished: nothing to offer.
    noteVersions(
      (await listCommunityScripts({ ids: ids.slice(0, 100), limit: 100 })).scripts,
    );
  } catch {
    // offline: ask again when the app comes back
    checkedAt = 0;
  }
}

createRoot(() =>
  createEffect(
    on(
      () => [currentUser()?.id, communityIds(chartIndicators()).join()] as const,
      ([user, ids], before) => {
        if (user && ids && (user !== before?.[0] || ids !== before[1]))
          void checkVersions();
      },
    ),
  ),
);
globalThis.document?.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && Date.now() - checkedAt > CHECK_EVERY_MS)
    void checkVersions();
});

/** The newer version offered for a chart indicator, if there is one. */
export const availableUpdate = (ref: IndicatorRef | undefined): number | undefined =>
  newerVersion(ref, latest());

/** Chart indicators with a newer version. */
export const updateCount = (): number =>
  chartIndicators().filter((i) => availableUpdate(i.ref) !== undefined).length;

// ---- using published scripts ----

/** Fetches the script and checks that it runs here; throws with a message to show. */
async function fetchRunnable(id: string): Promise<CommunityScript> {
  let script: CommunityScript;
  try {
    script = await getCommunityScript(id);
  } catch (e) {
    if (isApiError(e) && e.status === 404)
      throw new Error("The author has unpublished this script", { cause: e });
    throw e;
  }
  noteVersions([script]);
  const engine = pineEngine();
  if (!engine) throw new Error("The chart engine is not ready");
  await ensureLibraries(engine, [script.source]);
  const r = engine.compilePine(script.source);
  if (!r.ok)
    throw new Error(
      `The script does not compile: line ${r.diagnostics[0]?.line}: ${r.diagnostics[0]?.message}`,
    );
  return script;
}

export async function addFromCommunity(id: string): Promise<CommunityScript> {
  const script = await fetchRunnable(id);
  addChartIndicator(refOf(script));
  return script;
}

/** Moves the chart's copies of the script to the published version. */
export async function updateFromCommunity(id: string): Promise<CommunityScript> {
  const script = await fetchRunnable(id);
  takeCommunityVersion(script);
  return script;
}

/** Saves the source as a new script of the user; returns its name. */
export function copyToMyScripts(script: CommunityScript): string {
  return saveScript({ name: uniqueScriptName(script.title), source: script.source }).name;
}

// ---- publishing ----

/** Bumped after publishing or unpublishing: lists and publication info reload. */
const [revision, setRevision] = createSignal(0);

/** Publishes the saved script `id`, sending unsaved edits to the server first. */
export async function publish(
  id: string,
  title: string,
  description: string,
): Promise<CommunityScript> {
  await flushScripts();
  const s = scriptSyncState(id);
  if (!s?.synced || s.synced.source !== s.source)
    throw new Error(
      scriptsProblem()?.message ?? "The script is not saved on the server yet",
    );
  try {
    const done = await publishScript(id, s.synced.version, { title, description });
    noteVersions([done]);
    setRevision((r) => r + 1);
    return done;
  } catch (e) {
    if (isApiError(e) && e.status === 412)
      throw new Error("The script changed on another device; try again", { cause: e });
    throw e;
  }
}

/** Withdraws the publication of the user's script `id` (which may be deleted). */
export async function unpublish(id: string): Promise<void> {
  await unpublishScript(id);
  setRevision((r) => r + 1);
}

/**
 * What is published from the user's script: `null` = never published,
 * `undefined` = not known (loading, offline). Reloads after publishing.
 */
export function usePublication(id: () => string | undefined) {
  const [info] = createResource(
    () => {
      const script = id();
      return script && currentUser() ? { script, revision: revision() } : undefined;
    },
    async (k): Promise<CommunityScript | null | undefined> => {
      try {
        return await getPublication(k.script);
      } catch (e) {
        return isApiError(e) && e.status === 404 ? null : undefined;
      }
    },
  );
  return info;
}

// ---- browsing ----

export interface CommunityListState {
  scripts: CommunityScriptSummary[];
  total: number;
  loading: boolean;
  error?: string;
}

/** The published scripts matching `query()`, loaded while `active()`. */
export function useCommunityList(query: () => string, active: () => boolean) {
  const [state, setState] = createSignal<CommunityListState>({
    scripts: [],
    total: 0,
    loading: true,
  });
  let seq = 0;

  const load = async (more: boolean, delay = 0) => {
    const mine = ++seq;
    setState((s) => ({ ...s, loading: true, error: undefined }));
    if (delay) await new Promise((r) => setTimeout(r, delay));
    if (mine !== seq) return;
    const before = more ? state().scripts : [];
    try {
      const page = await listCommunityScripts({
        query: query().trim(),
        limit: PAGE,
        offset: before.length,
      });
      if (mine !== seq) return;
      noteVersions(page.scripts);
      // Entries shift when someone publishes between two pages.
      const seen = new Set(before.map((s) => s.id));
      const scripts = [...before, ...page.scripts.filter((s) => !seen.has(s.id))];
      setState({
        scripts,
        // An empty page ends the list even if the count says otherwise.
        total: page.scripts.length ? page.total : scripts.length,
        loading: false,
      });
    } catch (e) {
      if (mine === seq) setState((s) => ({ ...s, loading: false, error: errorText(e) }));
    }
  };

  createEffect(
    on(
      () => [active(), query().trim(), revision()] as const,
      ([on, q], before) => {
        if (on) void load(false, before?.[0] && before[1] !== q ? SEARCH_DEBOUNCE_MS : 0);
      },
    ),
  );

  return { state, more: () => void load(true), retry: () => void load(false) };
}
