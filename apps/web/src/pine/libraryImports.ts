// Completion of `import <owner>/<Name>/<version>` paths in the Pine editor:
// the user's own libraries and those other users published (`GET /libraries`).
// Pure so it is tested without CodeMirror.

export interface ImportableLibrary {
  owner: string;
  name: string;
  latest_version: number;
  mine: boolean;
  exports: { kind: string; name: string; signature: string }[];
}

export interface ImportOption {
  /** Replaces the path typed so far. */
  label: string;
  detail: string;
  /** Short list of exports. */
  info: string;
  boost: number;
}

/** The path being typed after `import` at the end of `lineBefore`, with its start column. */
export function importPrefix(
  lineBefore: string,
): { from: number; text: string } | undefined {
  const m = /^(\s*import\s+)([\w/]*)$/.exec(lineBefore);
  if (!m) return undefined;
  return { from: m[1]!.length, text: m[2]! };
}

/**
 * Options for the typed `prefix`: one per library with its latest version
 * first, then the older versions once the user typed `owner/Name/`.
 */
export function importOptions(prefix: string, libs: ImportableLibrary[]): ImportOption[] {
  const p = prefix.toLowerCase();
  const out: ImportOption[] = [];
  for (const l of libs) {
    const base = `${l.owner}/${l.name}/`;
    const info = l.exports
      .slice(0, 8)
      .map((e) => e.signature || e.name)
      .join("\n");
    const detail = l.mine ? "your library" : `by ${l.owner}`;
    const latest = `${base}${l.latest_version}`;
    if (latest.toLowerCase().startsWith(p) || base.toLowerCase().startsWith(p) || !p) {
      out.push({
        label: latest,
        detail: `latest · ${detail}`,
        info,
        boost: l.mine ? 2 : 1,
      });
    }
    if (p.startsWith(base.toLowerCase())) {
      for (let v = l.latest_version - 1; v >= 1; v--) {
        const label = `${base}${v}`;
        if (label.toLowerCase().startsWith(p))
          out.push({ label, detail: `version ${v}`, info: "", boost: 0 });
      }
    }
  }
  return out;
}
