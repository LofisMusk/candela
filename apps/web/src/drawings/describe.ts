// What an undo step did to the drawings, in words: "move Trend line". Pure.
import type { Change, Doc } from "../history/changes";
import { jsonEqual } from "../state/json";
import { drawingTitle } from "./tools";
import type { DrawingJson } from "./types";

const MAX_TITLE = 24;

function titleOf(doc: Doc): string {
  const d = doc as unknown as DrawingJson;
  // Entries of a newer app version are opaque here.
  const title =
    typeof d.kind === "string" ? drawingTitle({ ...d, style: d.style ?? {} }) : "";
  const line = title.replace(/\s+/g, " ").trim() || "drawing";
  return line.length > MAX_TITLE ? `${line.slice(0, MAX_TITLE - 1)}…` : line;
}

function describeUpdate(from: Doc, to: Doc): string {
  const title = titleOf(from);
  const changed = (key: string) => !jsonEqual(from[key], to[key]);
  const text = (d: Doc) => (d.style as { text?: string } | undefined)?.text;
  if (changed("points")) return `move ${title}`;
  if (changed("locked")) return `${to.locked ? "lock" : "unlock"} ${title}`;
  if (changed("visible")) return `${to.visible ? "show" : "hide"} ${title}`;
  if (text(from) !== text(to)) return `edit text of ${title}`;
  return `change ${title}`;
}

export function describeChanges(changes: readonly Change[]): string {
  const [first] = changes;
  if (!first) return "";
  const { from, to } = first;
  if (changes.length > 1) {
    const verb = changes.every((c) => !c.to)
      ? "remove"
      : changes.every((c) => !c.from)
        ? "add"
        : "change";
    return `${verb} ${changes.length} drawings`;
  }
  if (from && to) return describeUpdate(from, to);
  return `${to ? "add" : "remove"} ${titleOf((to ?? from)!)}`;
}
