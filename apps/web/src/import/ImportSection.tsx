// Settings > Import: bring data over from files the user exported from
// TradingView. Files are picked or dropped, recognised by their text, and each
// kind gets a preview with its own confirmation; nothing changes before that.
import { createSignal, For, Show } from "solid-js";
import { readFiles, type ReadFile, type Rejected } from "./files";
import HistoryImport from "./HistoryImport";
import "./import.css";
import ScriptsImport from "./ScriptsImport";
import WatchlistFileImport from "./WatchlistImport";

interface Batch {
  id: number;
  files: ReadFile[];
}

const ACCEPT = ".txt,.csv,.pine,text/plain,text/csv";

export default function ImportSection(props: { touch: boolean }) {
  const [batches, setBatches] = createSignal<Batch[]>([]);
  const [bad, setBad] = createSignal<Rejected[]>([]);
  const [over, setOver] = createSignal(false);
  const [reading, setReading] = createSignal(false);
  let input!: HTMLInputElement;
  let nextId = 0;

  const take = async (list: FileList | null | undefined) => {
    const files = [...(list ?? [])];
    if (!files.length || reading()) return;
    setReading(true);
    const got = await readFiles(files);
    setReading(false);
    setBad(got.bad);
    // Watchlists and histories stand alone; scripts are one list.
    const scripts = got.ok.filter((f) => f.kind === "script");
    const groups = got.ok.filter((f) => f.kind !== "script").map((f) => [f]);
    if (scripts.length) groups.push(scripts);
    setBatches((old) => [...old, ...groups.map((files) => ({ id: nextId++, files }))]);
  };
  const close = (id: number) => setBatches((old) => old.filter((b) => b.id !== id));

  return (
    <div
      class="im"
      onDragOver={(e) => {
        if (!e.dataTransfer?.types.includes("Files")) return;
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(false);
      }}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        void take(e.dataTransfer?.files);
      }}
    >
      <p class="st-note">
        Import from TradingView files: export them there yourself, then add them here.
        Nothing changes before you confirm.
      </p>
      <div class="st-group">
        <div class="st-row">
          <span class="st-row-main">
            <span>Watchlist</span>
            <span class="muted">.txt, from the watchlist menu, Export list</span>
          </span>
        </div>
        <div class="st-row">
          <span class="st-row-main">
            <span>Paper trading history</span>
            <span class="muted">
              .csv, from the trading panel menu, Export data, Order history
            </span>
          </span>
        </div>
        <div class="st-row">
          <span class="st-row-main">
            <span>Pine scripts</span>
            <span class="muted">.pine or .txt, many at once</span>
          </span>
        </div>
      </div>
      <div class="im-drop" classList={{ over: over() }}>
        <button
          type="button"
          class="pd-btn primary"
          disabled={reading()}
          onClick={() => input.click()}
        >
          {reading() ? "Reading…" : "Choose files"}
        </button>
        <Show when={!props.touch}>
          <span class="muted">or drop them here</span>
        </Show>
        <input
          ref={input}
          type="file"
          multiple
          hidden
          accept={ACCEPT}
          aria-label="Files to import"
          onChange={(e) => {
            void take(e.currentTarget.files).then(() => (input.value = ""));
          }}
        />
      </div>
      <Show when={bad().length}>
        <section class="st-section im-part" aria-label="Files not used">
          <h3>Not used</h3>
          <div class="st-group">
            <For each={bad()}>
              {(f) => (
                <div class="st-row">
                  <span class="st-row-main">
                    <span>{f.name}</span>
                    <span class="st-error">{f.error}</span>
                  </span>
                </div>
              )}
            </For>
          </div>
        </section>
      </Show>
      <For each={batches()}>
        {(b) => {
          const file = b.files[0]!;
          const onClose = () => close(b.id);
          if (file.kind === "script")
            return <ScriptsImport files={b.files} onClose={onClose} />;
          if (file.kind === "watchlist")
            return <WatchlistFileImport file={file} onClose={onClose} />;
          return <HistoryImport file={file} onClose={onClose} />;
        }}
      </For>
    </div>
  );
}
