// Planning the import of many Pine scripts: names, compile results, copies of
// scripts the user already has. Pure (the engine is passed in), tested in
// scripts.test.ts. Saving goes through the script store and its sync.

/** Limits of docs/api-scripts.md. */
export const MAX_NAME = 100;
export const MAX_SCRIPTS = 500;

interface Diagnostic {
  message: string;
  line: number;
}
export type Compile = (
  source: string,
) => { ok: true; title: string } | { ok: false; diagnostics: readonly Diagnostic[] };

export interface ScriptPlan {
  file: string;
  source: string;
  /** Name it is saved under (empty when it is skipped). */
  name: string;
  /**
   * `ok` compiles, `error` does not (saved all the same), `unchecked` there is
   * no engine to tell; the rest is not saved.
   */
  status: "ok" | "error" | "unchecked" | "copy" | "limit";
  /** The first error, or the name of the script it is a copy of. */
  detail?: string;
}

export const isSaved = (p: ScriptPlan) =>
  p.status === "ok" || p.status === "error" || p.status === "unchecked";

const chars = (s: string) => [...s];
// eslint-disable-next-line no-control-regex
const clean = (s: string) => s.replace(/[\u0000-\u001f\u007f]+/g, " ").trim();

/** `base`, or `base (2)`, ..., not in `taken` and at most {@link MAX_NAME} characters. */
export function uniqueName(base: string, taken: ReadonlySet<string>): string {
  const name = clean(base) || "Imported script";
  for (let i = 1; ; i++) {
    const suffix = i === 1 ? "" : ` (${i})`;
    const room = MAX_NAME - suffix.length;
    const candidate = chars(name).slice(0, room).join("").trimEnd() + suffix;
    if (!taken.has(candidate)) return candidate;
  }
}

/**
 * The title in the declaration of a script that does not compile. Only a plain
 * string literal; anything else would need the script to run.
 */
export function literalTitle(source: string): string | undefined {
  const m =
    /^[ \t]*(?:indicator|strategy|library|study)[ \t]*\(\s*(?:title\s*=\s*)?(["'])((?:\\.|(?!\1)[^\\\r\n])*)\1/m.exec(
      source,
    );
  return m?.[2]?.replace(/\\(.)/g, "$1") || undefined;
}

/** Line breaks and trailing blank lines differ between downloads of one script. */
const canonical = (source: string) => source.replace(/\r\n?/g, "\n").trimEnd();

export function planScripts(
  files: readonly { name: string; text: string }[],
  existing: readonly { name: string; source: string }[],
  compile: Compile | undefined,
): ScriptPlan[] {
  const taken = new Set(existing.map((s) => s.name));
  const known = new Map(existing.map((s) => [canonical(s.source), s.name]));
  let room = MAX_SCRIPTS - existing.length;
  return files.map((f) => {
    // A byte order mark is not part of the script.
    const source = f.text.replace(/^\ufeff/, "");
    const copy = known.get(canonical(source));
    if (copy !== undefined)
      return { file: f.name, source, name: "", status: "copy", detail: copy };
    if (room <= 0) return { file: f.name, source, name: "", status: "limit" };
    room--;
    const r = compile?.(source);
    const title = (r?.ok ? r.title : undefined) || literalTitle(source);
    const name = uniqueName(title ?? f.name.replace(/\.(pine|txt)$/i, ""), taken);
    taken.add(name);
    known.set(canonical(source), name);
    if (!r) return { file: f.name, source, name, status: "unchecked" };
    if (r.ok) return { file: f.name, source, name, status: "ok" };
    const d = r.diagnostics[0];
    return {
      file: f.name,
      source,
      name,
      status: "error",
      detail: d ? `Line ${d.line}: ${d.message}` : "Does not compile",
    };
  });
}
