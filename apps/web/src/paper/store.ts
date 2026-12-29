// Paper trading state: the user's accounts (REST, then live over the shared
// WebSocket for the selected one), the selected account (remembered in
// localStorage) and its fill history (paged REST plus live `filled` events).
import { batch, createEffect, createRoot, onCleanup } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { api, errorText } from "../api";
import { serverKey } from "../api/server";
import type { PaperAccount, PaperFill } from "../api/types";
import { showNotice } from "../chart/notice";
import { marketStream } from "../market/stream";
import * as rest from "./api";
import { eventNotice } from "./practice";
import {
  fillsFromEvents,
  mergeFills,
  pickAccount,
  removeAccount,
  upsertAccount,
} from "./reducer";

const PREFS_KEY = "candela.paper.v1";
const FILLS_PAGE = 100;

interface FillHistory {
  items: PaperFill[];
  /** `before` for the next older page; null when the oldest page is loaded. */
  next: number | null;
  loading: boolean;
  loaded: boolean;
  error?: string;
}

interface PaperState {
  status: "idle" | "loading" | "ready" | "error";
  error?: string;
  accounts: PaperAccount[];
  selected: string | null;
  /** The live subscription for the selected account failed. */
  liveError?: string;
  fills: Record<string, FillHistory>;
}

function readPreferred(): string | null {
  try {
    const v = JSON.parse(localStorage.getItem(serverKey(PREFS_KEY)) ?? "null") as {
      account?: unknown;
    } | null;
    return typeof v?.account === "string" ? v.account : null;
  } catch {
    return null;
  }
}

function writePreferred(id: string | null) {
  try {
    localStorage.setItem(
      serverKey(PREFS_KEY),
      JSON.stringify({ version: 1, account: id }),
    );
  } catch {
    // ignore
  }
}

const [state, setState] = createStore<PaperState>({
  status: "idle",
  accounts: [],
  selected: null,
  fills: {},
});

export const paper = state;

const message = errorText;

/** The selected account (live). */
export const selectedAccount = (): PaperAccount | undefined =>
  state.accounts.find((a) => a.id === state.selected);

export const accountById = (id: string | null | undefined) =>
  id ? state.accounts.find((a) => a.id === id) : undefined;

/** Loads the account list (once; `force` reloads). */
export async function loadAccounts(force = false): Promise<void> {
  if (!force && (state.status === "loading" || state.status === "ready")) return;
  setState("status", "loading");
  try {
    const list = await rest.listAccounts();
    batch(() => {
      setState("accounts", reconcile(list, { key: "id" }));
      setState("selected", pickAccount(list, state.selected ?? readPreferred()));
      setState("status", "ready");
      setState("error", undefined);
    });
  } catch (err) {
    batch(() => {
      setState("status", "error");
      setState("error", message(err));
    });
  }
}

export function selectAccount(id: string | null): void {
  setState("selected", id);
  writePreferred(id);
}

/** Applies a fresh account state (REST response or WebSocket). */
export function putAccount(acc: PaperAccount): void {
  setState("accounts", (list) => upsertAccount(list, acc));
}

function dropAccount(id: string) {
  batch(() => {
    setState("accounts", (list) => removeAccount(list, id));
    setState("fills", id, undefined!);
    if (state.selected === id) selectAccount(pickAccount(state.accounts, null));
  });
}

/**
 * Takes over an account that got imported trades and selects it. Its history is
 * read again: many fills arrived without events.
 */
export function putImportedAccount(acc: PaperAccount): void {
  batch(() => {
    putAccount(acc);
    setState("fills", acc.id, undefined!);
    selectAccount(acc.id);
  });
  void loadFills(acc.id);
}

// ---- account management ----

export async function createAccount(body: Parameters<typeof rest.createAccount>[0]) {
  const acc = await rest.createAccount(body);
  putAccount(acc);
  selectAccount(acc.id);
  return acc;
}

export async function updateAccount(
  id: string,
  body: Parameters<typeof rest.updateAccount>[1],
) {
  const acc = await rest.updateAccount(id, body);
  putAccount(acc);
  return acc;
}

export async function resetAccount(id: string, startingBalance?: string) {
  const acc = await rest.resetAccount(id, startingBalance);
  putAccount(acc);
  return acc;
}

export async function deleteAccount(id: string) {
  await rest.deleteAccount(id);
  dropAccount(id);
}

export async function adjustBalance(id: string, amount: string, withdraw: boolean) {
  const acc = withdraw ? await rest.withdraw(id, amount) : await rest.deposit(id, amount);
  putAccount(acc);
  return acc;
}

// ---- orders ----

export const placeOrder = rest.placeOrder;
export const modifyOrder = rest.modifyOrder;
export const cancelOrder = rest.cancelOrder;
export const closePosition = rest.closePosition;

// ---- fills ----

const emptyHistory = (): FillHistory => ({
  items: [],
  next: null,
  loading: false,
  loaded: false,
});

/** Loads the newest fills (`more`: the next older page). */
export async function loadFills(id: string, more = false): Promise<void> {
  const h = state.fills[id];
  if (h?.loading || (more && (!h || h.next === null))) return;
  if (!h) setState("fills", id, emptyHistory());
  setState("fills", id, { loading: true, error: undefined });
  try {
    const page = await rest.listFills(id, {
      before: more ? (h?.next ?? undefined) : undefined,
      limit: FILLS_PAGE,
    });
    if (!state.fills[id]) return; // account deleted meanwhile
    batch(() => {
      setState("fills", id, "items", (items) => mergeFills(items, page.fills));
      // A reload of the first page keeps the cursor of older pages already shown.
      if (more || !h?.loaded) setState("fills", id, "next", page.next_before ?? null);
      setState("fills", id, { loading: false, loaded: true });
    });
  } catch (err) {
    if (state.fills[id]) setState("fills", id, { loading: false, error: message(err) });
  }
}

export const fillHistory = (id: string | null | undefined): FillHistory | undefined =>
  id ? state.fills[id] : undefined;

// ---- live updates for the selected account ----

createRoot(() => {
  createEffect(() => {
    const id = state.selected;
    if (!id || state.status !== "ready") return;
    setState("liveError", undefined);
    const off = marketStream.subscribeAccount(id, (e) => {
      switch (e.type) {
        case "account":
          putAccount(e.account);
          return;
        case "account_events": {
          const text = eventNotice(e.events, "Paper");
          if (text) showNotice(text);
          const fills = fillsFromEvents(e.events);
          if (fills.length && state.fills[e.account])
            setState("fills", e.account, "items", (items) => mergeFills(items, fills));
          return;
        }
        case "account_deleted":
          dropAccount(e.account);
          return;
        case "error":
          if (e.code === "not_found") dropAccount(e.account);
          else setState("liveError", e.message);
          return;
        case "lagged":
          // The server re-sends the state; events may have been dropped.
          if (state.fills[id]?.loaded) void loadFills(id);
          return;
      }
    });
    onCleanup(off);
  });
});

api.onSession((user) => {
  if (user === null) {
    setState(
      reconcile({
        status: "idle",
        accounts: [],
        selected: null,
        fills: {},
      } as PaperState),
    );
  }
});
