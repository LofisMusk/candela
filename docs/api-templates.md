# Indicator templates API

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

## Document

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
