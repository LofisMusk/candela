// Screenshots of a journal entry: thumbnails, upload (file picker, paste, drop),
// a full-size viewer and delete. Images are downloaded with the access token and
// shown through `blob:` URLs, revoked when they are no longer shown.
import {
  For,
  Show,
  createEffect,
  createResource,
  createSignal,
  on,
  onCleanup,
  onMount,
  untrack,
} from "solid-js";
import { errorText } from "../api";
import type { JournalAttachment, JournalEntry } from "../api/types";
import Icon from "../ui/Icon";
import Modal, { Confirm } from "../ui/Modal";
import { journalChanged } from "./actions";
import {
  DEFAULT_LIMITS,
  deleteAttachment,
  downloadAttachment,
  filesFrom,
  formatBytes,
  getUsage,
  pastedName,
  planUpload,
  uploadAttachment,
  uploadErrorText,
} from "./attachments";

const editable = (el: EventTarget | null) =>
  el instanceof HTMLElement &&
  (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));

export default function AttachmentGallery(props: {
  entry: JournalEntry;
  touch?: boolean;
}) {
  let root!: HTMLElement;
  let picker!: HTMLInputElement;
  const [items, setItems] = createSignal<JournalAttachment[]>(props.entry.attachments);
  const [usage, { refetch }] = createResource(() => getUsage().catch(() => undefined));
  const limits = () => usage() ?? DEFAULT_LIMITS;
  const [uploading, setUploading] = createSignal<string[]>([]);
  const [errors, setErrors] = createSignal<string[]>([]);
  const [dragging, setDragging] = createSignal(false);
  const [viewing, setViewing] = createSignal<string>();
  const [confirm, setConfirm] = createSignal<JournalAttachment>();
  const [busy, setBusy] = createSignal(false);
  const [deleteError, setDeleteError] = createSignal<string>();

  // The list reloads after every change; follow it (another entry, or fresh data).
  createEffect(
    on(
      () => props.entry,
      (e) => setItems(e.attachments),
      { defer: true },
    ),
  );

  // ---- blob URLs: one per attachment id, revoked when it goes away ----
  const [urls, setUrls] = createSignal<Record<string, string | "error">>({});
  const loading = new Set<string>();
  const revoke = (id: string) => {
    const u = urls()[id];
    if (u && u !== "error") URL.revokeObjectURL(u);
  };
  createEffect(() => {
    const ids = new Set(items().map((a) => a.id));
    // Drop URLs of attachments no longer shown.
    const current = untrack(urls);
    const stale = Object.keys(current).filter((id) => !ids.has(id));
    if (stale.length) {
      stale.forEach(revoke);
      setUrls(Object.fromEntries(Object.entries(current).filter(([id]) => ids.has(id))));
    }
    for (const a of items()) {
      if (current[a.id] || loading.has(a.id)) continue;
      loading.add(a.id);
      downloadAttachment(a)
        .then((blob) => {
          if (!items().some((x) => x.id === a.id)) return;
          setUrls((u) => ({ ...u, [a.id]: URL.createObjectURL(blob) }));
        })
        .catch(() => setUrls((u) => ({ ...u, [a.id]: "error" })))
        .finally(() => loading.delete(a.id));
    }
  });
  onCleanup(() => Object.keys(urls()).forEach(revoke));

  // ---- upload ----
  const upload = async (files: File[]) => {
    if (!files.length) return;
    const plan = planUpload(files, items().length + uploading().length, limits());
    setErrors(plan.refused);
    if (!plan.accepted.length) return;
    const entryId = props.entry.id;
    const named = plan.accepted.map((f) => ({
      file: f,
      // Pasted screenshots come as "image.png"; give them a dated name.
      name: !f.name || f.name === "image.png" ? pastedName(f.type) : f.name,
    }));
    setUploading((u) => [...u, ...named.map((n) => n.name)]);
    const failed: string[] = [];
    for (const n of named) {
      try {
        const a = await uploadAttachment(entryId, n.file, n.name);
        if (props.entry.id === entryId) setItems((list) => [...list, a]);
      } catch (err) {
        failed.push(uploadErrorText(err, n.name, limits()));
      } finally {
        setUploading((u) => {
          const i = u.indexOf(n.name);
          return i < 0 ? u : [...u.slice(0, i), ...u.slice(i + 1)];
        });
      }
    }
    if (failed.length) setErrors((e) => [...e, ...failed]);
    void refetch();
    journalChanged();
  };

  onMount(() => {
    // Paste anywhere in this view (not into a text field, not in another dialog).
    const onPaste = (e: ClipboardEvent) => {
      if (editable(e.target)) return;
      const here = root.closest('[role="dialog"]');
      const there = (e.target as Element | null)?.closest?.('[role="dialog"]') ?? null;
      if (here !== there) return;
      const files = filesFrom(e.clipboardData);
      if (!files.length) return;
      e.preventDefault();
      void upload(files);
    };
    document.addEventListener("paste", onPaste);
    onCleanup(() => document.removeEventListener("paste", onPaste));
  });

  const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");

  // ---- delete ----
  const remove = async () => {
    const a = confirm();
    if (!a) return;
    setBusy(true);
    setDeleteError(undefined);
    try {
      await deleteAttachment(a);
      setItems((list) => list.filter((x) => x.id !== a.id));
      setConfirm(undefined);
      if (viewing() === a.id) setViewing(undefined);
      void refetch();
      journalChanged();
    } catch (err) {
      setDeleteError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const viewed = () => items().find((a) => a.id === viewing());
  const step = (d: number) => {
    const list = items();
    const i = list.findIndex((a) => a.id === viewing());
    if (i >= 0 && list.length > 1)
      setViewing(list[(i + d + list.length) % list.length]!.id);
  };
  // Arrow keys page through the images while the viewer is open.
  createEffect(() => {
    if (!viewing()) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") step(-1);
      else if (e.key === "ArrowRight") step(1);
      else return;
      e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  });

  return (
    <section
      ref={root}
      class="jr-att"
      classList={{ touch: !!props.touch, drop: dragging() }}
      aria-label="Attachments"
      onDragEnter={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        setDragging(true);
      }}
      onDragOver={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
      }}
      onDragLeave={(e) => {
        if (!root.contains(e.relatedTarget as Node | null)) setDragging(false);
      }}
      onDrop={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        setDragging(false);
        void upload(filesFrom(e.dataTransfer));
      }}
    >
      <div class="jr-att-head">
        <h4 class="fm-section">
          Attachments
          <Show when={items().length}>
            <span class="muted"> {items().length}</span>
          </Show>
        </h4>
        <span class="ds-spacer" />
        <Show when={usage()}>
          {(u) => (
            <span class="muted small" title="Attachment storage used">
              {formatBytes(u().used_bytes)} of {formatBytes(u().quota_bytes)}
            </span>
          )}
        </Show>
        <button
          type="button"
          class="pt-act"
          disabled={items().length >= limits().max_per_entry}
          onClick={() => picker.click()}
        >
          <Icon name="plus" size={14} /> Add image
        </button>
        <input
          ref={picker}
          type="file"
          accept={limits().content_types.join(",")}
          multiple
          hidden
          onChange={(e) => {
            const files = Array.from(e.currentTarget.files ?? []);
            e.currentTarget.value = "";
            void upload(files);
          }}
        />
      </div>
      <Show when={errors().length}>
        <div class="jr-att-errors" role="alert">
          <ul>
            <For each={errors()}>{(m) => <li>{m}</li>}</For>
          </ul>
          <button type="button" aria-label="Dismiss" onClick={() => setErrors([])}>
            <Icon name="close" size={14} />
          </button>
        </div>
      </Show>
      <Show
        when={items().length || uploading().length}
        fallback={
          <p class="muted jr-att-empty">
            {props.touch
              ? "Add screenshots of the chart (PNG, JPEG, WebP or GIF)."
              : "Drop or paste screenshots here, or use Add image. PNG, JPEG, WebP or GIF, up to " +
                formatBytes(limits().max_file_bytes) +
                " each."}
          </p>
        }
      >
        <ul class="jr-att-grid">
          <For each={items()}>
            {(a) => (
              <li>
                <button
                  type="button"
                  class="jr-thumb"
                  title={`${a.file_name} · ${formatBytes(a.size)}`}
                  onClick={() => setViewing(a.id)}
                >
                  <Show
                    when={urls()[a.id] && urls()[a.id] !== "error"}
                    fallback={
                      <span class="muted small">
                        {urls()[a.id] === "error" ? "Not available" : "Loading…"}
                      </span>
                    }
                  >
                    <img src={urls()[a.id]} alt={a.file_name} />
                  </Show>
                </button>
                <button
                  type="button"
                  class="jr-thumb-del"
                  aria-label={`Delete ${a.file_name}`}
                  title="Delete"
                  onClick={() => setConfirm(a)}
                >
                  <Icon name="trash" size={14} />
                </button>
              </li>
            )}
          </For>
          <For each={uploading()}>
            {(name) => (
              <li>
                <span class="jr-thumb pending" title={name}>
                  <span class="muted small">Uploading…</span>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>

      <Show when={viewed()}>
        {(a) => (
          <Modal
            title={a().file_name}
            mode={props.touch ? "full" : "dialog"}
            width={1100}
            class="jr-viewer"
            onClose={() => setViewing(undefined)}
            actions={
              <>
                <Show when={urls()[a().id] && urls()[a().id] !== "error"}>
                  <a
                    class="pt-act jr-viewer-act"
                    href={urls()[a().id]}
                    download={a().file_name}
                  >
                    Download
                  </a>
                </Show>
                <button
                  type="button"
                  class="pt-act jr-viewer-act"
                  onClick={() => {
                    // Read before closing: the accessor is stale once the viewer is gone.
                    const target = a();
                    setViewing(undefined);
                    setConfirm(target);
                  }}
                >
                  Delete
                </button>
              </>
            }
          >
            <div class="jr-viewer-body">
              <Show
                when={urls()[a().id] && urls()[a().id] !== "error"}
                fallback={<p class="muted">Loading…</p>}
              >
                <img src={urls()[a().id]} alt={a().file_name} />
              </Show>
              <div class="jr-viewer-foot muted small">
                <Show when={items().length > 1}>
                  <button
                    type="button"
                    class="pt-act"
                    aria-label="Previous image"
                    onClick={() => step(-1)}
                  >
                    ‹
                  </button>
                </Show>
                <span>
                  {formatBytes(a().size)} · {new Date(a().created_at).toLocaleString()}
                  <Show when={items().length > 1}>
                    {" "}
                    · {items().findIndex((x) => x.id === a().id) + 1} of {items().length}
                  </Show>
                </span>
                <Show when={items().length > 1}>
                  <button
                    type="button"
                    class="pt-act"
                    aria-label="Next image"
                    onClick={() => step(1)}
                  >
                    ›
                  </button>
                </Show>
              </div>
            </div>
          </Modal>
        )}
      </Show>
      <Show when={confirm()}>
        {(a) => (
          <Confirm
            title="Delete attachment"
            message={<p>Delete “{a().file_name}”? This cannot be undone.</p>}
            confirm="Delete"
            danger
            mode={props.touch ? "sheet" : "dialog"}
            busy={busy()}
            error={deleteError()}
            onConfirm={() => void remove()}
            onClose={() => {
              setConfirm(undefined);
              setDeleteError(undefined);
            }}
          />
        )}
      </Show>
    </section>
  );
}
