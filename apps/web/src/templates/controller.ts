// What every list of saved templates does: load, save as, overwrite, rename, delete. The
// server holds the only copy, so the list is read whenever it is shown and after each
// write; a template changed on another device meanwhile is reported, not overwritten.
import { createResource, createSignal } from "solid-js";
import { errorText, isApiError } from "../api/errors";
import { freeName } from "./names";

export interface TemplateItem {
  id: string;
  name: string;
  version: number;
}

export interface TemplateSource<T extends TemplateItem> {
  load: () => Promise<T[]>;
  /** Shown until `load` answers. */
  cached?: T[];
  /** Saves under `name`; `content`: also what the template holds now. Version 0 creates. */
  put: (id: string, version: number, name: string, content: boolean) => Promise<unknown>;
  remove: (id: string, version: number) => Promise<unknown>;
  newId: () => string;
}

export interface TemplateAsk<T> {
  kind: "overwrite" | "delete";
  template: T;
}

const CONFLICT =
  "This template was changed on another device. The list is up to date now, try again.";

export type Templates<T extends TemplateItem> = ReturnType<typeof createTemplates<T>>;

export function createTemplates<T extends TemplateItem>(source: TemplateSource<T>) {
  // Reading a resource that failed throws, so what was seen last is kept here.
  const [items, setItems] = createSignal<T[]>(source.cached ?? []);
  const [list, { refetch }] = createResource(async () => {
    const next = await source.load();
    setItems(() => next);
    return true;
  });
  const [name, setName] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal<string>();
  const [ask, setAsk] = createSignal<TemplateAsk<T>>();
  const [renaming, setRenaming] = createSignal<string>();

  /** Runs one request at a time, then reads the list again. True when it worked. */
  const run = async (request: () => Promise<unknown>): Promise<boolean> => {
    if (busy()) return false;
    setBusy(true);
    setFailed(undefined);
    let ok = true;
    try {
      await request();
      setRenaming(undefined);
    } catch (e) {
      ok = false;
      const gone = isApiError(e) && (e.status === 412 || e.status === 404);
      setFailed(gone ? CONFLICT : errorText(e));
    }
    setAsk(undefined);
    await Promise.resolve(refetch()).catch(() => undefined);
    setBusy(false);
    return ok;
  };

  return {
    items,
    loading: () => list.loading,
    error: () => failed() ?? (list.error ? errorText(list.error) : undefined),
    busy,
    name,
    setName,
    renaming,
    setRenaming,
    ask,
    setAsk,
    run,
    /** Saves under the typed name; a name that is taken asks to overwrite. */
    async save(): Promise<boolean> {
      const wanted = name().trim();
      if (!wanted) return false;
      const same = items().find((t) => t.name.toLowerCase() === wanted.toLowerCase());
      if (same) {
        setAsk({ kind: "overwrite", template: same });
        return false;
      }
      return run(async () => {
        await source.put(source.newId(), 0, wanted, true);
        setName("");
      });
    },
    rename(t: T, to: string): void {
      const wanted = to.trim();
      if (!wanted || wanted === t.name) return void setRenaming(undefined);
      const others = items().filter((o) => o.id !== t.id);
      const free = freeName(
        wanted,
        others.map((o) => o.name),
      );
      void run(() => source.put(t.id, t.version, free, false));
    },
    /** Does what is being asked. */
    confirm(): Promise<boolean> {
      const a = ask();
      if (!a) return Promise.resolve(false);
      const { id, version, name: old } = a.template;
      return run(async () => {
        if (a.kind === "delete") return source.remove(id, version);
        await source.put(id, version, old, true);
        setName("");
      });
    },
    /** Closes the question, if there is one. */
    dismiss(): boolean {
      if (!ask()) return false;
      setAsk(undefined);
      return true;
    },
  };
}
