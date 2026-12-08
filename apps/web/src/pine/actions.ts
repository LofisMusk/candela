// Actions shared by the indicators dialog, the indicator menu, the Pine editor
// and the phone screens.
import { createSignal } from "solid-js";
import { MAX_SCRIPT_BYTES, checkScriptText, ImportError } from "./importUrl";
import { addChartIndicator, pineEngine, saveScript, uniqueScriptName } from "./store";
import type { PineDiagnostic } from "./types";

/** What the Pine editor should open next (the desktop shell shows the tab). */
export type EditorRequest =
  | { kind: "script"; scriptId: string }
  | { kind: "copy"; name: string; source: string }
  | { kind: "new" };

const [editorRequest, setEditorRequest] = createSignal<
  (EditorRequest & { seq: number }) | null
>(null);
export { editorRequest };
let seq = 0;

export function openInEditor(req: EditorRequest): void {
  setEditorRequest({ ...req, seq: ++seq });
}

export const NEW_SCRIPT = `//@version=6
indicator("My script")
plot(close)
`;

/** The title a script declares (`indicator("…")`), if it compiles. */
export function declaredTitle(source: string): string | undefined {
  const r = pineEngine()?.compilePine(source);
  return r?.ok ? r.title || undefined : undefined;
}

/** Saves a new script and puts it on the chart; returns diagnostics if it does not compile. */
export function addNewScriptToChart(
  name: string,
  source: string,
): { ok: true } | { ok: false; diagnostics: PineDiagnostic[] } {
  const r = pineEngine()?.compilePine(source);
  if (r && !r.ok) return { ok: false, diagnostics: r.diagnostics };
  const script = saveScript({
    name: uniqueScriptName(declaredTitle(source) ?? name),
    source,
  });
  addChartIndicator({ kind: "script", scriptId: script.id, source });
  return { ok: true };
}

/** Reads a `.pine` / `.txt` file the user picked. */
export async function readScriptFile(
  file: File,
): Promise<{ name: string; source: string }> {
  if (file.size > MAX_SCRIPT_BYTES)
    throw new ImportError("The file is too large for a script.");
  const source = checkScriptText(await file.text());
  return { name: file.name.replace(/\.(pine|txt)$/i, "") || "Imported script", source };
}

/** Opens the system file picker for one script file. */
export function pickScriptFile(): Promise<File | undefined> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = ".pine,.txt,text/plain";
    input.addEventListener("change", () => resolve(input.files?.[0]));
    input.addEventListener("cancel", () => resolve(undefined));
    input.click();
  });
}

/** Saves the source as `<name>.pine` (download). */
export function exportScript(name: string, source: string): void {
  const safe = name.replace(/[\\/:*?"<>|]+/g, " ").trim() || "script";
  const url = URL.createObjectURL(new Blob([source], { type: "text/plain" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = `${safe}.pine`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
