// What the tab strip does with the account's layouts: new, open, rename, delete, and a tab
// moved into a window of its own. The tabs themselves are in state/tabs.ts.
import { api, errorText, isApiError } from "../api";
import { showNotice } from "../chart/notice";
import { newId } from "../pine/storage";
import { openAppWindow } from "../shell";
import {
  DEFAULT_LAYOUT_ID,
  MAX_LAYOUTS,
  cleanName,
  closeTab,
  moveTab,
  newLayoutName,
  newTabContent,
  openTab,
  renameTab,
  selectTab,
  type StoredLayoutInfo,
} from "../state/tabs";
import { layouts, refreshLayouts, setTabs, tabs } from "../state/tabsStore";
import { activeChart } from "../state/workspace";
import { createLayout, liveLayout } from "../state/workspaceSync";

const path = (id: string) => `/api/v1/layouts/${encodeURIComponent(id)}`;
const living = () => layouts().filter((l) => !l.deleted);

export const selectLayoutTab = (id: string) => setTabs(selectTab(tabs(), id));
export const closeLayoutTab = (id: string) => setTabs(closeTab(tabs(), id));
export const moveLayoutTab = (id: string, index: number) =>
  setTabs(moveTab(tabs(), id, index));
export const openLayoutTab = (l: StoredLayoutInfo) =>
  setTabs(openTab(tabs(), { id: l.id, name: l.name }));

let creating = false;
/** A new layout with the chart in front's symbol and interval, in a new tab. */
export async function newLayoutTab(): Promise<void> {
  if (creating) return;
  if (living().length >= MAX_LAYOUTS) {
    showNotice(`At most ${MAX_LAYOUTS} layouts: delete one to make room.`);
    return;
  }
  creating = true;
  const id = `tab-${newId()}`.slice(0, 64);
  const name = newLayoutName(living().map((l) => l.name));
  try {
    await createLayout(id, name, newTabContent(liveLayout(), activeChart().id));
    setTabs(openTab(tabs(), { id, name }));
    void refreshLayouts();
  } catch (err) {
    showNotice(
      isApiError(err, "limit_reached")
        ? `At most ${MAX_LAYOUTS} layouts: delete one to make room.`
        : `No new tab: ${errorText(err)}`,
    );
  } finally {
    creating = false;
  }
}

/** The version the server has, for `If-Match`. */
async function versionOf(id: string): Promise<number | undefined> {
  await refreshLayouts();
  return layouts().find((l) => l.id === id && !l.deleted)?.version;
}

/** Writes with the version the server has, again when another write came first. */
async function withVersion(id: string, write: (version: number) => Promise<unknown>) {
  for (let attempt = 0; ; attempt++) {
    const version = await versionOf(id);
    if (version === undefined) throw new Error("the layout is gone");
    try {
      return await write(version);
    } catch (err) {
      if (attempt < 2 && isApiError(err, "version_conflict")) continue;
      throw err;
    }
  }
}

export async function renameLayout(id: string, name: string): Promise<void> {
  const n = cleanName(name);
  if (!n) return;
  setTabs(renameTab(tabs(), id, n));
  try {
    await withVersion(id, (v) =>
      api.exchange("put", path(id), { name: n }, { headers: { "If-Match": `"${v}"` } }),
    );
  } catch (err) {
    showNotice(`Not renamed: ${errorText(err)}`);
  }
  void refreshLayouts();
}

/** Deletes a layout of the account (never the default one) and closes its tab. */
export async function deleteLayout(id: string): Promise<void> {
  if (id === DEFAULT_LAYOUT_ID) return;
  try {
    await withVersion(id, (v) =>
      api.exchange("delete", path(id), undefined, { headers: { "If-Match": `"${v}"` } }),
    );
  } catch (err) {
    showNotice(`Not deleted: ${errorText(err)}`);
    return;
  }
  let t = tabs();
  if (t.tabs.length === 1) t = openTab(t, { id: DEFAULT_LAYOUT_ID, name: "Default" });
  setTabs(closeTab(t, id));
  void refreshLayouts();
}

/** The tab leaves this window and opens in a new one (the last tab stays). */
export function moveTabToNewWindow(id: string): void {
  if (tabs().tabs.length < 2) return;
  openAppWindow(`/?layout=${encodeURIComponent(id)}`);
  setTabs(closeTab(tabs(), id));
}
