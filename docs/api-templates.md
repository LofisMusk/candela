# Templates API

Indicator templates first, [drawing templates](#drawing-templates) below. Both work the same way.

## Indicator templates

A template is a named set of chart indicators (inputs, visibility, order, script sources) on the user's account. All endpoints need `Authorization: Bearer <access token>`; errors are problem documents as everywhere. Schemas: `/api/v1/openapi.json`, tag `templates`.

| Method and path | Purpose |
|---|---|
| `GET /api/v1/indicator-templates` | `{ templates: [{ id, name, version, count, updated_at }] }`, sorted by name, without the indicators |
| `GET /api/v1/indicator-templates/{id}` | The template with `indicators`; `ETag` is its version |
| `PUT /api/v1/indicator-templates/{id}` | `{ name, indicators? }` with `If-Match`: `"0"` creates, a version overwrites. Without `indicators` the stored ones stay (rename) |
| `DELETE /api/v1/indicator-templates/{id}` | With `If-Match`; `204` |

The client chooses the `id` (1–64 of `A-Z a-z 0-9 _ -`), so a create can be retried. Writes use the versions of [drawings](api-drawings.md): `412 version_conflict` (the current version is in `ETag`) after a change on another device, `428 precondition_required` without `If-Match`, `404 not_found` once deleted.

Unlike drawings and scripts there are no tombstones and no WebSocket notices: clients keep no copy, they read the list when they show it.

Limits: 100 templates per user (`422 limit_reached`), 1–100 indicators, 2 MiB as compact JSON (`413 too_large`), names of 1–100 characters. Two templates may share a name; the web app offers to overwrite instead.

### Document

`indicators` is an array in the order of the status lines, which is also the order of the panes. The server checks only that every entry is an object with a string `ref.kind` and returns it as written, so entries of a newer app survive. Clients skip kinds they do not know.

```ts
type TemplateIndicator =
  | { ref: { kind: "volume" }; visible: boolean }        // absent = the chart had no volume
  | { ref: { kind: "builtin"; id: string }               // the current library version is used
         | { kind: "script"; source: string; scriptId?: string;
             community?: { id: string; version: number; title: string; author: string } };
      inputs: Record<string, number | boolean | string | null>;   // overrides by input id
      visible: boolean };
```

A script carries its source, so the template works after the script was deleted or unpublished. `scriptId` and `community` only keep "Update on chart" and the offer of newer versions working.

## Drawing templates

A drawing template is a named style for one kind of drawing (`trend_line`, `fib_retracement`, …), on the user's account.

| Method and path | Purpose |
|---|---|
| `GET /api/v1/drawing-templates` | `{ templates: [{ id, kind, name, version, updated_at, settings }] }`, sorted by name; `?kind=trend_line` for one kind. Complete, so there is no `GET` for a single one |
| `PUT /api/v1/drawing-templates/{id}` | `{ name, kind?, settings? }` with `If-Match`: `"0"` creates and needs both `kind` and `settings`, a version overwrites. Without `settings` the stored ones stay (rename). The kind never changes: another one is `422` |
| `DELETE /api/v1/drawing-templates/{id}` | With `If-Match`; `204` |

Ids, versions and errors are those of indicator templates, also without tombstones and notices. Limits: 200 templates per user over all kinds (`422 limit_reached`), 16 KiB of settings as compact JSON (`413 too_large`), names of 1–100 characters.

### Settings

```ts
interface DrawingSettings {
  style: {                          // fields of DrawingStyle (crates/AGENTS.md), by the kind's options
    color?: string;                 // "color"; absent = the theme's colour, and it keeps following the theme
    width?: number; lineStyle?: "solid" | "dashed" | "dotted";   // "line"
    fillColor?: string;             // "fill"; absent = the default fill
    extendLeft?: boolean; extendRight?: boolean;                 // "extend"
    levels?: { value: number; color?: string; visible?: boolean }[];   // "levels"; absent = the kind's
    hideLabels?: boolean;           // "labels"
    fontSize?: number;              // "text"
  };
  position?: { accountSize: number; risk: number; riskUnit: "percent" | "amount" };   // long and short positions
}
```

- **Only what the style bar shows for the kind** (`KindInfo.options`). Never content: points, text, whether a polyline is closed, lock, visibility.
- **An absent field is the kind's default** (`KindInfo.style`). Applying a template sets every field of the kind, the absent ones back to the default, so the result does not depend on the drawing's old style.
- The server checks that `settings` is an object and that the kind is a plausible name, and returns the rest as written. Clients leave out fields they do not know or cannot read; a rename keeps them.
- A template belongs to one kind. Related kinds (trend line and ray) do not share templates, because their options and defaults differ.
