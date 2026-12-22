// Recognising picked files. What a file is follows from its text, with the
// extension as a hint: watchlists and scripts are both `.txt`. Contents are
// untrusted and only ever shown as text. Pure, tested in files.test.ts.

export type FileKind = "watchlist" | "history" | "script";

/** Limits of the server (docs/api-paper.md "Import", docs/api-scripts.md). */
export const MAX_BYTES: Record<FileKind, number> = {
  watchlist: 1024 * 1024,
  history: 5 * 1024 * 1024,
  script: 256 * 1024,
};
export const MAX_FILES = 500;

const LIMIT_TEXT: Record<FileKind, string> = {
  watchlist: "Larger than 1 MB, too large for a watchlist",
  history: "Larger than 5 MB; export a shorter period",
  script: "Larger than 256 KB, too large for a script",
};

/** Text of a file: UTF-8, or UTF-16 with a byte order mark (spreadsheet exports). */
export function decode(bytes: Uint8Array): string {
  const label =
    bytes[0] === 0xff && bytes[1] === 0xfe
      ? "utf-16le"
      : bytes[0] === 0xfe && bytes[1] === 0xff
        ? "utf-16be"
        : "utf-8";
  return new TextDecoder(label).decode(bytes);
}

const DECLARATION = /^[ \t]*(?:indicator|strategy|library|study)[ \t]*\(/m;
const ENTRY = /^(?:###.*|[A-Z0-9_]+:[^\s:,;]+)$/i;

const looksLikeScript = (text: string) =>
  /^\s*\/\/\s*@version\s*=/m.test(text) || DECLARATION.test(text);

/** Mostly `EXCHANGE:TICKER` entries and `###` headers. */
function looksLikeWatchlist(text: string): boolean {
  const items = text
    .slice(0, 20_000)
    .split(/[,;\t\r\n]+/)
    .map((s) => s.trim())
    .filter(Boolean);
  const known = items.filter((s) => ENTRY.test(s)).length;
  return known > 0 && known * 2 >= items.length;
}

export type Detected = { kind: FileKind } | { error: string };

/** What a file is, or why it cannot be used. */
export function detect(name: string, text: string, size: number): Detected {
  const ext = /\.([a-z0-9]+)$/i.exec(name)?.[1]?.toLowerCase() ?? "";
  if (!text.trim()) return { error: "The file is empty" };
  if (text.includes("\0")) return { error: "Not a text file" };
  const sized = (kind: FileKind): Detected =>
    size > MAX_BYTES[kind] ? { error: LIMIT_TEXT[kind] } : { kind };
  if (ext === "pine") return sized("script");
  // The header comes first, so a list of symbols in quotes is no CSV.
  const head = text.trimStart().split(/\r?\n/, 1)[0]!.toLowerCase();
  const table = /[,;\t]/.test(head) && !looksLikeWatchlist(head);
  if (ext !== "csv" && looksLikeScript(text)) return sized("script");
  if (table && (ext === "csv" || (head.includes("symbol") && head.includes("side"))))
    return sized("history");
  if (looksLikeWatchlist(text)) return sized("watchlist");
  if (ext === "csv") return sized("history");
  return { error: "Neither a watchlist, an order history nor a Pine script" };
}

export interface ReadFile {
  name: string;
  text: string;
  kind: FileKind;
}
export type Rejected = { name: string; error: string };

/** Reads and recognises picked files; a bad one never stops the others. */
export async function readFiles(
  files: readonly File[],
): Promise<{ ok: ReadFile[]; bad: Rejected[] }> {
  const ok: ReadFile[] = [];
  const bad: Rejected[] = [];
  for (const file of files.slice(0, MAX_FILES)) {
    const reject = (error: string) => bad.push({ name: file.name, error });
    if (file.size > MAX_BYTES.history) {
      reject("Larger than 5 MB");
      continue;
    }
    try {
      const text = decode(new Uint8Array(await file.arrayBuffer()));
      const got = detect(file.name, text, file.size);
      if ("error" in got) reject(got.error);
      else ok.push({ name: file.name, text, kind: got.kind });
    } catch {
      reject("The file cannot be read");
    }
  }
  for (const file of files.slice(MAX_FILES))
    bad.push({ name: file.name, error: `More than ${MAX_FILES} files at once` });
  return { ok, bad };
}
