// The Pine editor (desktop bottom panel). Loaded lazily: CodeMirror and the
// language mode stay out of the main bundle.
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import {
  forceLinting,
  lintGutter,
  lintKeymap,
  linter,
  type Diagnostic,
} from "@codemirror/lint";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { EditorSelection, EditorState, type Extension } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
import {
  For,
  Show,
  createEffect,
  createResource,
  createSignal,
  on,
  onCleanup,
  onMount,
} from "solid-js";
import { errorText, isApiError } from "../api/errors";
import { currentUser } from "../auth/session";
import {
  ensureLibraries,
  forgetLibraryErrors,
  importProblem,
  librariesRevision,
  rememberLibrary,
} from "./libraries";
import { importOptions, importPrefix } from "./libraryImports";
import {
  getLibrary,
  listLibraries,
  publishLibraryVersion,
  setLibraryPublished,
} from "./scriptsApi";
import ContextMenu from "../ui/ContextMenu";
import Icon from "../ui/Icon";
import { menuEntries } from "../ui/menu";
import {
  NEW_SCRIPT,
  declaredTitle,
  editorRequest,
  exportScript,
  pickScriptFile,
  readScriptFile,
  type EditorRequest,
} from "./actions";
import PublishDialog from "./PublishDialog";
import { usePublication } from "./community";
import { ImportError, fetchScript } from "./importUrl";
import { pine } from "./language";
import {
  addChartIndicator,
  builtinIndicators,
  chartIndicators,
  deleteScript,
  indicatorLogs,
  pineEngine,
  renameScript,
  saveScript,
  scriptById,
  scriptOnChart,
  uniqueScriptName,
  updateScriptOnChart,
  userScripts,
  flushScripts,
  scriptSyncState,
  scriptsProblem,
} from "./store";
import type { PineCompileResult, PineDiagnostic, PineUpgradeResult } from "./types";
import { isUpgradable, logTime, mergeLogs } from "./upgrade";
import "./editor.css";

const DRAFT_KEY = "candela.pine-editor.v1";
/** The last editor request handled (a remounted editor must not replay old ones). */
let handledRequest = 0;

interface Draft {
  scriptId?: string;
  name: string;
  source: string;
  dirty: boolean;
}

function loadDraft(): Draft | undefined {
  try {
    const v = JSON.parse(
      localStorage.getItem(DRAFT_KEY) ?? "null",
    ) as Partial<Draft> | null;
    if (v && typeof v.source === "string" && typeof v.name === "string")
      return {
        scriptId: typeof v.scriptId === "string" ? v.scriptId : undefined,
        name: v.name,
        source: v.source,
        dirty: v.dirty === true,
      };
  } catch {
    // ignore
  }
  return undefined;
}

const theme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--c-bg-chart)",
    color: "var(--c-text-primary)",
    fontSize: "13px",
  },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.5" },
  ".cm-content": { caretColor: "var(--c-text-primary)" },
  ".cm-gutters": {
    backgroundColor: "var(--c-bg-panel)",
    color: "var(--c-text-secondary)",
    border: "none",
    borderRight: "1px solid var(--c-border)",
  },
  ".cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--c-bg-hover) 45%, transparent)",
  },
  ".cm-activeLineGutter": { backgroundColor: "var(--c-bg-hover)" },
  "&.cm-focused .cm-cursor": { borderLeftColor: "var(--c-text-primary)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground":
    { backgroundColor: "color-mix(in srgb, var(--c-accent) 28%, transparent)" },
  ".cm-selectionMatch": {
    backgroundColor: "color-mix(in srgb, var(--c-accent) 14%, transparent)",
  },
  "&.cm-focused .cm-matchingBracket": {
    backgroundColor: "color-mix(in srgb, var(--c-accent) 20%, transparent)",
    outline: "none",
  },
  ".cm-panels": {
    backgroundColor: "var(--c-bg-panel)",
    color: "var(--c-text-primary)",
    borderColor: "var(--c-border)",
  },
  ".cm-panels input, .cm-panels button": { font: "inherit", fontSize: "12px" },
  ".cm-tooltip": {
    backgroundColor: "var(--c-bg-panel)",
    border: "1px solid var(--c-border)",
    borderRadius: "var(--radius-control)",
  },
  ".cm-diagnostic": { fontFamily: "var(--font-ui)" },
  ".cm-diagnostic-error": { borderLeftColor: "var(--c-down)" },
  ".cm-lint-marker": { width: "12px", height: "12px" },
});

/** Pine editor with live diagnostics and the user's script library. */
export default function PineEditor() {
  let host!: HTMLDivElement;
  let view: EditorView | undefined;
  const [scriptId, setScriptId] = createSignal<string>();
  const [name, setName] = createSignal("Untitled script");
  const [dirty, setDirty] = createSignal(false);
  const [result, setResult] = createSignal<PineCompileResult>();
  const [status, setStatus] = createSignal<{ text: string; error?: boolean }>();
  const [menu, setMenu] = createSignal(false);
  const [importOpen, setImportOpen] = createSignal(false);
  const [importUrl, setImportUrl] = createSignal("");
  const [importing, setImporting] = createSignal(false);
  const [renaming, setRenaming] = createSignal(false);
  /** The source declares v4/v5 (upgraded automatically before it compiles). */
  const [upgradable, setUpgradable] = createSignal(false);
  const [upgraded, setUpgraded] = createSignal<PineUpgradeResult>();
  const [consoleOpen, setConsoleOpen] = createSignal(false);
  const [publishing, setPublishing] = createSignal(false);
  /** Bumped after publishing or a visibility change: reload the library info. */
  const [libraryTick, setLibraryTick] = createSignal(0);

  const source = () => view?.state.doc.toString() ?? "";
  const onChart = () => {
    const id = scriptId();
    return id !== undefined && scriptOnChart(id);
  };

  let statusTimer: ReturnType<typeof setTimeout> | undefined;
  const say = (text: string, error = false) => {
    setStatus({ text, error });
    clearTimeout(statusTimer);
    if (!error) statusTimer = setTimeout(() => setStatus(undefined), 2500);
  };

  let draftTimer: ReturnType<typeof setTimeout> | undefined;
  const saveDraft = () => {
    clearTimeout(draftTimer);
    draftTimer = setTimeout(() => {
      const d: Draft = {
        scriptId: scriptId(),
        name: name(),
        source: source(),
        dirty: dirty(),
      };
      try {
        localStorage.setItem(DRAFT_KEY, JSON.stringify(d));
      } catch {
        // storage full or blocked: the draft lives only in memory
      }
    }, 400);
  };

  const lint = (v: EditorView): Diagnostic[] => {
    const engine = pineEngine();
    if (!engine) return [];
    const doc = v.state.doc.toString();
    void ensureLibraries(engine, [doc]);
    const r = engine.compilePine(doc);
    setResult(r);
    setUpgradable(isUpgradable(doc));
    if (r.ok) return [];
    const len = v.state.doc.length;
    return r.diagnostics.map((d) => {
      const from = Math.min(Math.max(0, d.from), len);
      return {
        from,
        to: Math.min(Math.max(from, d.to), len),
        severity: "error",
        message: withImportProblem(engine, doc, d.message),
      };
    });
  };

  /** The server's reason ("not published by its owner") for a failed import. */
  const withImportProblem = (
    engine: NonNullable<ReturnType<typeof pineEngine>>,
    doc: string,
    message: string,
  ) => {
    if (!message.startsWith("Cannot import")) return message;
    const path = engine
      .pineImports(doc)
      .find((i) => message.includes(`'${i.path}'`))?.path;
    const why = path && importProblem(path);
    return why ? `Cannot import '${path}': ${why}` : message;
  };

  /** Libraries offered after `import` (loaded on first use, refreshed after publishing). */
  let importable: Promise<Awaited<ReturnType<typeof listLibraries>>> | undefined;
  const completeImport = async (ctx: CompletionContext) => {
    const line = ctx.state.doc.lineAt(ctx.pos);
    const p = importPrefix(line.text.slice(0, ctx.pos - line.from));
    if (!p) return null;
    importable ??= listLibraries().catch(() => {
      importable = undefined;
      return [];
    });
    const libs = await importable;
    const options = importOptions(p.text, libs).map((o) => ({
      label: o.label,
      detail: o.detail,
      info: o.info || undefined,
      boost: o.boost,
      type: "namespace",
    }));
    return { from: line.from + p.from, options, validFor: /^[\w/]*$/ };
  };

  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightSpecialChars(),
    history(),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    bracketMatching(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    pine(),
    lintGutter(),
    linter(lint, { delay: 300 }),
    autocompletion({ override: [completeImport], activateOnTyping: true }),
    keymap.of([
      { key: "Mod-Enter", preventDefault: true, run: () => (addOrUpdate(), true) },
      { key: "Mod-s", preventDefault: true, run: () => (save(), true) },
      indentWithTab,
      ...defaultKeymap,
      ...historyKeymap,
      ...searchKeymap,
      ...lintKeymap,
    ]),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) {
        setDirty(true);
        saveDraft();
      }
    }),
    theme,
  ];

  const load = (d: {
    scriptId?: string;
    name: string;
    source: string;
    dirty?: boolean;
  }) => {
    setScriptId(d.scriptId);
    setName(d.name);
    setResult(undefined);
    setUpgradable(isUpgradable(d.source));
    setUpgraded(undefined);
    setRenaming(false);
    view?.setState(EditorState.create({ doc: d.source, extensions }));
    setDirty(d.dirty ?? false);
    saveDraft();
  };

  const confirmDiscard = () =>
    !dirty() || window.confirm("Discard the unsaved changes in the Pine editor?");

  const open = (req: EditorRequest) => {
    if (req.kind === "script" && req.scriptId === scriptId()) return;
    if (!confirmDiscard()) return;
    if (req.kind === "script") {
      const s = scriptById(req.scriptId);
      if (s) load({ scriptId: s.id, name: s.name, source: s.source });
    } else if (req.kind === "copy") {
      load({ name: req.name, source: req.source, dirty: true });
    } else {
      load({ name: "Untitled script", source: NEW_SCRIPT, dirty: true });
    }
    view?.focus();
  };

  onMount(() => {
    const draft = loadDraft();
    const latest = userScripts()
      .slice()
      .sort((a, b) => b.updated - a.updated)[0];
    const initial = draft ?? {
      scriptId: latest?.id,
      name: latest?.name ?? "Untitled script",
      source: latest?.source ?? NEW_SCRIPT,
      dirty: false,
    };
    // A draft of a script deleted meanwhile becomes an unsaved script.
    if (initial.scriptId && !scriptById(initial.scriptId)) {
      initial.scriptId = undefined;
      initial.dirty = true;
    }
    view = new EditorView({
      parent: host,
      state: EditorState.create({ doc: initial.source, extensions }),
    });
    setScriptId(initial.scriptId);
    setName(initial.name);
    setDirty(initial.dirty);
    onCleanup(() => {
      clearTimeout(statusTimer);
      view?.destroy();
      view = undefined;
    });
  });

  // Requests from the indicator menu ("Edit source", "Open source as a copy").
  createEffect(
    on(editorRequest, (req) => {
      if (!req || !view || req.seq <= handledRequest) return;
      handledRequest = req.seq;
      open(req);
    }),
  );
  // Lint again once the engine has loaded, and when library sources arrived.
  createEffect(() => {
    librariesRevision();
    if (pineEngine() && view) forceLinting(view);
  });

  // The open script changed on another device: follow it unless edited here.
  createEffect(
    on(
      () => {
        const id = scriptId();
        return id ? userScripts().find((x) => x.id === id) : undefined;
      },
      (s) => {
        if (!s || dirty() || !view) return;
        if (s.source !== source())
          load({ scriptId: s.id, name: s.name, source: s.source });
        else if (s.name !== name()) setName(s.name);
      },
    ),
  );

  // ---- community ----

  /** The script the publish dialog is open for. */
  const [publishId, setPublishId] = createSignal<string>();
  const publication = usePublication(() =>
    result() && result()!.kind !== "library" ? scriptId() : undefined,
  );

  const openPublish = () => {
    if (!result()?.ok) return say("Fix the errors before publishing", true);
    const id = dirty() || !scriptId() ? save() : scriptId();
    if (id) setPublishId(id);
  };

  // ---- libraries ----

  /** The library title when the editor holds a `library()` script. */
  const libraryTitle = () => {
    const r = result();
    if (!r || r.kind !== "library") return undefined;
    return r.ok ? (r.library?.title ?? r.title) : declaredTitle(source());
  };
  const [libraryInfo, { refetch: refetchLibrary }] = createResource(
    () => {
      const title = libraryTitle();
      const owner = currentUser()?.username;
      return title && owner ? { owner, title, tick: libraryTick() } : undefined;
    },
    async (k) => {
      try {
        return await getLibrary(k.owner, k.title);
      } catch (e) {
        if (isApiError(e) && e.status === 404) return null; // not published yet
        throw e;
      }
    },
  );

  const publish = async () => {
    const engine = pineEngine();
    const r = result();
    if (!engine || !r) return;
    if (!r.ok) {
      say("Fix the errors before publishing", true);
      return;
    }
    const id = dirty() || !scriptId() ? save() : scriptId();
    if (!id) return;
    setPublishing(true);
    try {
      await flushScripts();
      const s = scriptSyncState(id);
      if (!s?.synced || s.synced.source !== s.source) {
        say(
          scriptsProblem()?.message ?? "The script is not saved on the server yet",
          true,
        );
        return;
      }
      const v = await publishLibraryVersion(id, s.synced.version);
      rememberLibrary(engine, v.path, v.source);
      forgetLibraryErrors();
      importable = undefined;
      setLibraryTick((t) => t + 1);
      say(`Published ${v.path}`);
    } catch (e) {
      say(
        isApiError(e) && e.status === 412
          ? "The script changed on another device; try again"
          : errorText(e),
        true,
      );
    } finally {
      setPublishing(false);
    }
  };

  const togglePublished = async (published: boolean) => {
    const info = libraryInfo();
    if (!info) return;
    try {
      await setLibraryPublished(info.library.owner, info.library.name, published);
      forgetLibraryErrors();
      importable = undefined;
      void refetchLibrary();
    } catch (e) {
      say(errorText(e), true);
    }
  };

  const save = (): string | undefined => {
    const src = source();
    const id = scriptId();
    const n = id ? name() : uniqueScriptName(declaredTitle(src) ?? name());
    const s = saveScript({ id, name: n, source: src });
    setScriptId(s.id);
    setName(s.name);
    setDirty(false);
    saveDraft();
    say("Saved");
    return s.id;
  };

  const jumpTo = (d: Pick<PineDiagnostic, "from">) => {
    if (!view) return;
    const pos = Math.min(d.from, view.state.doc.length);
    view.dispatch({ selection: EditorSelection.cursor(pos), scrollIntoView: true });
    view.focus();
  };

  const addOrUpdate = () => {
    const engine = pineEngine();
    if (!engine || !view) return;
    const src = source();
    const r = engine.compilePine(src);
    setResult(r);
    if (!r.ok) {
      say(`Fix ${r.diagnostics.length === 1 ? "the error" : "the errors"} first`, true);
      if (r.diagnostics[0]) jumpTo(r.diagnostics[0]);
      return;
    }
    const id = save();
    if (!id) return;
    if (scriptOnChart(id)) {
      updateScriptOnChart(id, src);
      say("Updated on the chart");
    } else {
      addChartIndicator({ kind: "script", scriptId: id, source: src });
      say("Added to the chart");
    }
  };

  const remove = () => {
    const id = scriptId();
    if (!id) {
      if (confirmDiscard()) load({ name: "Untitled script", source: NEW_SCRIPT });
      return;
    }
    if (
      !window.confirm(
        `Delete “${name()}”? Indicators already on the chart keep working with their copy.${
          publication()?.published
            ? " It stays published in Community; unpublish it first to withdraw it."
            : ""
        }`,
      )
    )
      return;
    deleteScript(id);
    setDirty(false);
    const next = userScripts()[0];
    load(
      next
        ? { scriptId: next.id, name: next.name, source: next.source }
        : { name: "Untitled script", source: NEW_SCRIPT },
    );
    say("Deleted");
  };

  const commitRename = (value: string) => {
    setRenaming(false);
    const n = value.trim();
    if (!n || n === name()) return;
    const unique = uniqueScriptName(n, scriptId());
    setName(unique);
    const id = scriptId();
    if (id) renameScript(id, unique);
    saveDraft();
  };

  const imported = (s: { name: string; source: string }) => {
    if (!confirmDiscard()) return;
    load({ name: declaredTitle(s.source) ?? s.name, source: s.source, dirty: true });
    setImportOpen(false);
    setImportUrl("");
    say("Imported. Save it or add it to the chart.");
  };

  const importFile = async () => {
    const file = await pickScriptFile();
    if (!file) return;
    try {
      imported(await readScriptFile(file));
    } catch (err) {
      say(err instanceof ImportError ? err.message : "Could not read the file", true);
    }
  };

  const importFromUrl = async (e: Event) => {
    e.preventDefault();
    if (!importUrl().trim()) return;
    setImporting(true);
    try {
      imported(await fetchScript(importUrl()));
    } catch (err) {
      say(err instanceof ImportError ? err.message : "Import failed", true);
    } finally {
      setImporting(false);
    }
  };

  const showUpgraded = () => {
    const engine = pineEngine();
    if (engine) setUpgraded(engine.upgradePine(source()));
  };

  /** The upgrade result when it succeeded. */
  const upgradedOk = () => {
    const r = upgraded();
    return r?.ok ? r : undefined;
  };

  const replaceWithUpgraded = () => {
    const r = upgradedOk();
    if (!view || !r) return;
    if (
      !confirm("Replace the editor contents with the upgraded v6 code? Undo restores it.")
    )
      return;
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: r.source } });
    setUpgraded(undefined);
    view.focus();
  };

  /** `log.*()` messages of the chart indicators made from this script. */
  const logs = () => {
    const id = scriptId();
    if (id === undefined) return [];
    return mergeLogs(
      chartIndicators()
        .filter((i) => i.ref.kind === "script" && i.ref.scriptId === id)
        .map((i) => indicatorLogs(i.uid)),
    );
  };

  const errors = () => {
    const r = result();
    return r && !r.ok ? r.diagnostics : [];
  };

  const publishLabel = () =>
    publication()?.published ? `Published v${publication()!.version}…` : "Publish…";
  const libraryPath = () => {
    const info = libraryInfo();
    if (info === null) return "Not published yet";
    return info
      ? `${info.library.owner}/${info.library.name}/${info.library.latest_version}`
      : "";
  };
  const toggleUpgraded = () => (upgraded() ? setUpgraded(undefined) : showUpgraded());

  /** What a narrow panel has no room for (`.pe-wide` in editor.css), by its button. */
  const [moreMenu, setMoreMenu] = createSignal<HTMLButtonElement>();
  const moreActions = () => {
    const kind = result()?.kind;
    const library = libraryTitle();
    return menuEntries([
      { label: "Rename", icon: "edit", run: () => setRenaming(true) },
      { label: "Export", icon: "download", run: () => exportScript(name(), source()) },
      !!result() &&
        kind !== "library" && {
          label: publishLabel(),
          icon: "publish",
          disabled: !pineEngine(),
          run: openPublish,
        },
      !!library && {
        label: publishing() ? "Publishing…" : "Publish new version",
        icon: "publish",
        disabled: publishing() || !pineEngine(),
        run: () => void publish(),
      },
      !!library &&
        !!libraryInfo() && {
          label: "Published",
          checked: libraryInfo()!.library.published,
          run: () => void togglePublished(!libraryInfo()!.library.published),
        },
      upgradable() && {
        label: "Show upgraded code",
        checked: upgraded() !== undefined,
        run: toggleUpgraded,
      },
      "separator",
      { label: "Delete", icon: "trash", danger: true, run: remove },
    ]);
  };

  return (
    <div class="pe" classList={{ long: !!libraryTitle() || upgradable() }}>
      <div class="pe-bar" role="toolbar" aria-label="Pine editor">
        <div class="pe-pop">
          <Show
            when={!renaming()}
            fallback={
              <input
                class="pe-rename"
                aria-label="Script name"
                value={name()}
                ref={(el) => setTimeout(() => el.select())}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitRename(e.currentTarget.value);
                  if (e.key === "Escape") setRenaming(false);
                }}
                onBlur={(e) => commitRename(e.currentTarget.value)}
              />
            }
          >
            <button
              type="button"
              class="pe-btn pe-name"
              aria-haspopup="menu"
              aria-expanded={menu()}
              title="Open a script"
              onClick={() => setMenu(!menu())}
            >
              <span>{name()}</span>
              <Show when={dirty()}>
                <span
                  class="pe-dirty"
                  title="Unsaved changes"
                  aria-label="Unsaved changes"
                />
              </Show>
              <Icon name="chev" size={14} />
            </button>
          </Show>
          <Show when={menu()}>
            <div class="pe-menu" role="menu" onPointerLeave={() => setMenu(false)}>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(false);
                  open({ kind: "new" });
                }}
              >
                <Icon name="plus" />
                New script
              </button>
              <Show when={userScripts().length}>
                <span class="pe-menu-head">My scripts</span>
                <For each={userScripts()}>
                  {(s) => (
                    <button
                      type="button"
                      role="menuitem"
                      classList={{ current: s.id === scriptId() }}
                      onClick={() => {
                        setMenu(false);
                        open({ kind: "script", scriptId: s.id });
                      }}
                    >
                      {s.name}
                    </button>
                  )}
                </For>
              </Show>
              <span class="pe-menu-head">Built-in library (opens a copy)</span>
              <For each={builtinIndicators()}>
                {(b) => (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setMenu(false);
                      const src = pineEngine()?.builtinIndicatorSource(b.id);
                      if (src) open({ kind: "copy", name: b.title, source: src });
                    }}
                  >
                    {b.title}
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
        <span class="pe-sep" />
        <button type="button" class="pe-btn" title="Save (Mod+S)" onClick={() => save()}>
          Save
        </button>
        <button type="button" class="pe-btn pe-wide" onClick={() => setRenaming(true)}>
          Rename
        </button>
        <button type="button" class="pe-btn pe-wide" onClick={remove}>
          Delete
        </button>
        <span class="pe-sep" />
        <div class="pe-pop">
          <button
            type="button"
            class="pe-btn"
            aria-expanded={importOpen()}
            onClick={() => setImportOpen(!importOpen())}
          >
            Import
            <Icon name="chev" size={14} />
          </button>
          <Show when={importOpen()}>
            <form class="pe-menu pe-import" onSubmit={importFromUrl}>
              <button
                type="button"
                class="pe-menu-item"
                onClick={() => {
                  setImportOpen(false);
                  void importFile();
                }}
              >
                From a .pine file…
              </button>
              <label class="pe-menu-head" for="pe-url">
                From a GitHub, Gist or raw link
              </label>
              <div class="pe-url">
                <input
                  id="pe-url"
                  type="url"
                  placeholder="https://github.com/…/script.pine"
                  value={importUrl()}
                  onInput={(e) => setImportUrl(e.currentTarget.value)}
                  onKeyDown={(e) => e.key === "Escape" && setImportOpen(false)}
                />
                <button type="submit" class="pe-btn primary" disabled={importing()}>
                  {importing() ? "…" : "Import"}
                </button>
              </div>
            </form>
          </Show>
        </div>
        <button
          type="button"
          class="pe-btn pe-wide"
          onClick={() => exportScript(name(), source())}
        >
          Export
        </button>
        <Show when={result() && result()!.kind !== "library"}>
          <button
            type="button"
            class="pe-btn pe-wide"
            disabled={!pineEngine()}
            title={
              publication()?.published
                ? "Publish a new version, change the details or unpublish"
                : "Save and share this script, with its code, with everyone on this server"
            }
            onClick={openPublish}
          >
            {publishLabel()}
          </button>
        </Show>
        <Show when={libraryTitle()}>
          <span class="pe-sep pe-wide" />
          <span class="pe-lib pe-wide" title="Imported as user/Library/version">
            {libraryPath()}
          </span>
          <button
            type="button"
            class="pe-btn pe-wide"
            disabled={publishing() || !pineEngine()}
            title="Save and publish the next version; earlier versions stay importable"
            onClick={() => void publish()}
          >
            {publishing() ? "Publishing…" : "Publish new version"}
          </button>
          <Show when={libraryInfo()}>
            <label
              class="pe-check pe-wide"
              title="Let other users of this server import every version of this library"
            >
              <input
                type="checkbox"
                checked={libraryInfo()!.library.published}
                onChange={(e) => void togglePublished(e.currentTarget.checked)}
              />
              Published
            </label>
          </Show>
        </Show>
        <Show when={upgradable()}>
          <button
            type="button"
            class="pe-btn pe-wide"
            aria-pressed={upgraded() !== undefined}
            title="This script is Pine v4/v5; Candela upgrades it to v6 before running it"
            onClick={toggleUpgraded}
          >
            Show upgraded code
          </button>
        </Show>
        <button
          type="button"
          class="pe-btn"
          aria-pressed={consoleOpen()}
          title="log.info / log.warning / log.error output of this script on the chart"
          onClick={() => setConsoleOpen(!consoleOpen())}
        >
          Console
          <Show when={logs().length}>
            <span class="pe-count">{logs().length}</span>
          </Show>
        </button>
        <button
          type="button"
          class="pe-btn pe-more"
          aria-label="More actions"
          title="More actions"
          aria-haspopup="menu"
          aria-expanded={!!moreMenu()}
          onClick={(e) => setMoreMenu(moreMenu() ? undefined : e.currentTarget)}
        >
          <Icon name="dots" />
        </button>
        <Show when={moreMenu()} keyed>
          {(button) => (
            <ContextMenu
              x={button.getBoundingClientRect().left}
              y={button.getBoundingClientRect().bottom + 4}
              anchor={button}
              label="More actions"
              title={libraryTitle() ? libraryPath() : undefined}
              entries={moreActions()}
              onClose={() => setMoreMenu(undefined)}
            />
          )}
        </Show>
        <span class="pe-spacer" />
        <Show when={scriptsProblem() && !status()}>
          <span class="pe-status error" title={scriptsProblem()!.message}>
            Not synced: {scriptsProblem()!.message}
          </span>
        </Show>
        <Show
          when={status()}
          fallback={
            <Show
              when={errors().length}
              fallback={
                <Show when={result()?.ok}>
                  <span class="pe-status ok">No errors</span>
                </Show>
              }
            >
              <button
                type="button"
                class="pe-status error"
                title={errors()[0]!.message}
                onClick={() => jumpTo(errors()[0]!)}
              >
                {errors().length === 1 ? "1 error" : `${errors().length} errors`} · line{" "}
                {errors()[0]!.line}: {errors()[0]!.message}
              </button>
            </Show>
          }
        >
          {(s) => (
            <span class={`pe-status ${s().error ? "error" : "ok"}`}>{s().text}</span>
          )}
        </Show>
        <button
          type="button"
          class="pe-btn primary"
          title="Mod+Enter"
          disabled={!pineEngine()}
          onClick={addOrUpdate}
        >
          {onChart() ? "Update on chart" : "Add to chart"}
        </button>
      </div>
      <Show when={upgraded()}>
        {(r) => (
          <div class="pe-upgrade" role="region" aria-label="Upgraded code">
            <div class="pe-upgrade-head">
              <Show
                when={upgradedOk()}
                fallback={
                  <span class="pe-status error">The script cannot be upgraded</span>
                }
              >
                {(ok) => (
                  <span>
                    {ok().changed
                      ? `Upgraded from v${ok().fromVersion} to v6 · ${ok().changes.length} changes (read-only)`
                      : "Already Pine v6"}
                  </span>
                )}
              </Show>
              <span class="pe-spacer" />
              <Show when={r().ok}>
                <button type="button" class="pe-btn" onClick={replaceWithUpgraded}>
                  Replace editor contents
                </button>
              </Show>
              <button type="button" class="pe-btn" onClick={() => setUpgraded(undefined)}>
                Close
              </button>
            </div>
            <div class="pe-upgrade-body">
              <ul class="pe-changes">
                <For
                  each={(() => {
                    const x = r();
                    return x.ok ? x.changes : x.diagnostics;
                  })()}
                >
                  {(c) => (
                    <li>
                      <button type="button" onClick={() => jumpTo(c)}>
                        <span class="pe-line">{c.line}</span>
                        {c.message}
                      </button>
                    </li>
                  )}
                </For>
              </ul>
              <Show when={upgradedOk()}>
                {(ok) => <pre class="pe-upgraded">{ok().source}</pre>}
              </Show>
            </div>
          </div>
        )}
      </Show>
      <div class="pe-code" ref={host} />
      <Show when={consoleOpen()}>
        <div class="pe-console" role="log" aria-label="Script console">
          <Show
            when={logs().length}
            fallback={
              <span class="pe-console-empty">
                {scriptId() !== undefined
                  ? "No messages. Add the script to the chart and call log.info() to print here."
                  : "Save the script and add it to the chart to see its log.info() output."}
              </span>
            }
          >
            <For each={logs()}>
              {(l) => (
                <div class={`pe-log ${l.level}`}>
                  <span class="pe-log-time">{logTime(l.time)}</span>
                  <span class="pe-log-level">{l.level}</span>
                  <span class="pe-log-msg">{l.message}</span>
                  <button
                    type="button"
                    class="pe-log-line"
                    title={`bar ${l.barIndex}${l.confirmed ? "" : " (live tick)"}`}
                    onClick={() => jumpTo(l)}
                  >
                    line {l.line}
                  </button>
                </div>
              )}
            </For>
          </Show>
        </div>
      </Show>
      <Show when={publishId()} keyed>
        {(id) => (
          <PublishDialog
            scriptId={id}
            onClose={(text) => {
              setPublishId(undefined);
              if (text) say(text);
            }}
          />
        )}
      </Show>
    </div>
  );
}
