// The entry list behind both journal screens: filters, paging, and a reload
// whenever an entry is saved or deleted anywhere in the app.
import { createEffect, createSignal, on } from "solid-js";
import { errorText } from "../api";
import type { JournalEntry } from "../api/types";
import { journalVersion } from "./actions";
import { listEntries, type JournalFilters } from "./api";

export function createJournalList() {
  const [filters, setFilters] = createSignal<JournalFilters>({});
  const [entries, setEntries] = createSignal<JournalEntry[]>([]);
  const [total, setTotal] = createSignal(0);
  const [loading, setLoading] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [error, setError] = createSignal<string>();
  let request = 0;

  const load = async (more: boolean) => {
    const id = ++request;
    setLoading(true);
    setError(undefined);
    try {
      const page = await listEntries(filters(), more ? entries().length : 0);
      if (id !== request) return; // filters changed meanwhile
      setEntries(more ? [...entries(), ...page.entries] : page.entries);
      setTotal(page.total);
      setLoaded(true);
    } catch (err) {
      if (id === request) setError(errorText(err));
    } finally {
      if (id === request) setLoading(false);
    }
  };

  // Typing in the symbol/tag boxes: wait for a pause.
  let timer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on([filters, journalVersion], () => {
      clearTimeout(timer);
      timer = setTimeout(() => void load(false), loaded() ? 250 : 0);
    }),
  );

  return {
    filters,
    setFilter: <K extends keyof JournalFilters>(key: K, value: JournalFilters[K]) =>
      setFilters({ ...filters(), [key]: value || undefined }),
    clearFilters: () => setFilters({}),
    entries,
    total,
    loading,
    loaded,
    error,
    hasMore: () => entries().length < total(),
    more: () => void load(true),
    reload: () => void load(false),
  };
}

export type JournalList = ReturnType<typeof createJournalList>;

export const activeFilterCount = (f: JournalFilters) =>
  Object.values(f).filter((v) => v !== undefined && v !== "").length;
