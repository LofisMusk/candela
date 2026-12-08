// Importing a Pine script from a URL: a GitHub file, a Gist or any raw HTTPS
// link, fetched directly by the browser (GitHub's raw hosts and API allow it).
// tradingview.com is refused on purpose: it has no public API and automated
// access breaks its terms (docs/pine.md).

export const MAX_SCRIPT_BYTES = 512 * 1024;

export type ResolvedUrl =
  | { kind: "raw"; url: string; name: string }
  | { kind: "gist"; api: string; file?: string };

export class ImportError extends Error {}

const baseName = (path: string) => {
  const file = decodeURIComponent(path.split("/").filter(Boolean).at(-1) ?? "");
  return file.replace(/\.(pine|txt|pinescript)$/i, "") || "Imported script";
};

/** Works out where the script's text is for a pasted link. */
export function resolveScriptUrl(input: string): ResolvedUrl {
  let url: URL;
  try {
    url = new URL(input.trim());
  } catch {
    throw new ImportError("Enter a full link starting with https://");
  }
  const host = url.hostname.toLowerCase();
  if (host === "tradingview.com" || host.endsWith(".tradingview.com"))
    throw new ImportError(
      "Scripts can't be imported from tradingview.com. Paste the source, or use a GitHub or Gist link.",
    );
  if (url.protocol !== "https:")
    throw new ImportError("Only https:// links are supported.");

  if (host === "github.com" || host === "www.github.com") {
    // /owner/repo/blob/<ref>/<path> or /owner/repo/raw/<ref>/<path>
    const m = /^\/([^/]+)\/([^/]+)\/(?:blob|raw)\/(.+)$/.exec(url.pathname);
    if (!m)
      throw new ImportError("Link to a file in the repository (…/blob/…/script.pine).");
    return {
      kind: "raw",
      url: `https://raw.githubusercontent.com/${m[1]}/${m[2]}/${m[3]}`,
      name: baseName(m[3]!),
    };
  }
  if (host === "gist.github.com") {
    // /user/<id>, /<id>, optionally #file-<name-with-dashes>
    const id = url.pathname.split("/").filter(Boolean).at(-1);
    if (!id || !/^[0-9a-f]+$/i.test(id))
      throw new ImportError("That is not a Gist link.");
    const file = url.hash.startsWith("#file-") ? url.hash.slice(6) : undefined;
    return file
      ? { kind: "gist", api: `https://api.github.com/gists/${id}`, file }
      : { kind: "gist", api: `https://api.github.com/gists/${id}` };
  }
  return { kind: "raw", url: url.href, name: baseName(url.pathname) };
}

interface GistFile {
  filename: string;
  content?: string;
  truncated?: boolean;
  raw_url?: string;
  size?: number;
}

/** Gist anchors are the file name in lower case with non-alphanumerics as dashes. */
const gistAnchor = (name: string) => name.toLowerCase().replace(/[^a-z0-9]/g, "-");

export function pickGistFile(files: GistFile[], anchor?: string): GistFile | undefined {
  if (anchor) {
    const hit = files.find((f) => gistAnchor(f.filename) === anchor.toLowerCase());
    if (hit) return hit;
  }
  return files.find((f) => /\.pine$/i.test(f.filename)) ?? files[0];
}

async function readText(res: Response): Promise<string> {
  if (!res.ok)
    throw new ImportError(
      res.status === 404
        ? "Not found (is it public?)"
        : `Download failed (${res.status})`,
    );
  const length = Number(res.headers.get("content-length") ?? 0);
  if (length > MAX_SCRIPT_BYTES)
    throw new ImportError("The file is too large for a script.");
  const text = await res.text();
  if (text.length > MAX_SCRIPT_BYTES)
    throw new ImportError("The file is too large for a script.");
  return text;
}

export function checkScriptText(text: string): string {
  const head = text.trimStart().slice(0, 100).toLowerCase();
  if (head.startsWith("<!doctype") || head.startsWith("<html"))
    throw new ImportError(
      "That link is a web page, not a script. Use the raw file link.",
    );
  if (!text.trim()) throw new ImportError("The file is empty.");
  return text;
}

const OPTS: RequestInit = { credentials: "omit", referrerPolicy: "no-referrer" };

/** Downloads a script; throws ImportError with a readable message. */
export async function fetchScript(
  input: string,
  fetchFn: typeof fetch = fetch,
): Promise<{ name: string; source: string }> {
  const target = resolveScriptUrl(input);
  try {
    if (target.kind === "raw") {
      const text = await readText(await fetchFn(target.url, OPTS));
      return { name: target.name, source: checkScriptText(text) };
    }
    const res = await fetchFn(target.api, {
      ...OPTS,
      headers: { Accept: "application/vnd.github+json" },
    });
    const json = JSON.parse(await readText(res)) as { files?: Record<string, GistFile> };
    const file = pickGistFile(Object.values(json.files ?? {}), target.file);
    if (!file) throw new ImportError("The Gist has no files.");
    let text = file.content ?? "";
    if (file.truncated && file.raw_url)
      text = await readText(await fetchFn(file.raw_url, OPTS));
    return { name: baseName(file.filename), source: checkScriptText(text) };
  } catch (err) {
    if (err instanceof ImportError) throw err;
    throw new ImportError("Could not download the script (network or CORS error).");
  }
}
