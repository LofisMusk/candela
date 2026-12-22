# Pine scripts and libraries API (client contract)

A user's Pine scripts live on the server and follow them across devices. A **library** script (`library("Title")`) can publish immutable **versions** that scripts import with `import <username>/<Title>/<version> [as alias]`. An indicator or strategy can be published to [the community](#community-scripts): everyone on the server. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are in the OpenAPI document (tags `scripts`, `libraries` and `community`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

## Scripts

| Request | Success |
|---|---|
| `GET /scripts` | `200 { scripts: ScriptSummary[] }`, sorted by name then id; deleted scripts stay listed as tombstones |
| `GET /scripts/{id}` (optional `If-None-Match`) | `200 Script` + `ETag`, or `304` if that version is current |
| `PUT /scripts/{id}` `{ name, source }` + `If-Match` | `200 Script` + `ETag` (the new version) |
| `DELETE /scripts/{id}` + `If-Match` | `200 Script` (the tombstone, new version) + `ETag` |

```json
{
  "id": "6f1c2a7e-3b9d-4d55-9a49-0d1e6c1b2f10",
  "name": "Geo helpers",
  "kind": "library",
  "source": "//@version=6\nlibrary(\"Geo\")\nexport mid(float a, float b) => (a + b) / 2\n",
  "version": 4,
  "created_at": 1765152000000,
  "updated_at": 1765173600123,
  "deleted": false,
  "library": { "name": "Geo", "latest_version": 2, "published": true }
}
```

- **Ids are chosen by the client**: 1–64 characters of `A-Z a-z 0-9 _ -` (a UUID works). Other ids → `422` (`field: "id"`). Scripts belong to their owner: another user's id is simply a different script.
- `kind` is read from the declaration statement (`indicator`, `strategy`, `library`; `indicator` when there is none). Sources that do not compile are stored too (drafts sync).
- `library` is set for library scripts whose title is a valid library name (ASCII letters, digits, `_`, not starting with a digit): the library it publishes to, its newest version (`null` before the first) and whether it is published.
- Limits: name 1–100 characters (trimmed, no control characters), source at most 256 KiB (`413 too_large`), 500 live scripts per user (`422 limit_reached`; tombstones do not count, restoring one does).

### Versions and conflicts

Same rules as the drawings sync ([api-drawings.md](api-drawings.md#versions)):

- Every write (deletes too) bumps `version`; the `ETag` is the quoted version.
- `PUT` and `DELETE` need `If-Match: "<version>"` (`428 precondition_required` without). `"0"` creates the script. Writing a tombstone's version restores it.
- A stale `If-Match` → `412 version_conflict` with the current version in `ETag`. Fetch, merge, retry.
- `DELETE` leaves a **tombstone** (`deleted: true`, `source: ""`) so other devices learn about the delete. Its published library versions and its [community publication](#community-scripts) stay.

### Real-time

After `{ "op": "scripts_subscribe" }` on the WebSocket ([api-market.md](api-market.md)) the server answers `scripts_subscribed` and then sends, after every write by any client of the user (this one included):

```json
{ "type": "scripts_changed", "id": "6f1c…", "version": 5, "deleted": false }
{ "type": "scripts_lagged", "dropped": 3 }
```

`scripts_lagged` means notices were lost: compare every script's version with `GET /scripts`. `scripts_unsubscribe` stops them (`not_subscribed` if there was no subscription).

### Client sync (web app)

`apps/web/src/pine/sync.ts`. Every script on a device has its text plus `synced`, the server state it is based on.

1. On sign-in: `GET /scripts`; unknown or newer scripts are fetched, tombstones remove local copies that have no unsaved changes; then every unsaved script is sent.
2. Edits are sent (debounced) with `PUT` and `If-Match: <synced.version>`, or `"0"` for a script the server never saw.
3. On `412`: fetch the script and merge per field (name, source). If both sides changed the source differently, the id takes the server's text and ours becomes a new script "<name> (conflict copy)". A delete here that meets an edit elsewhere keeps the edit; an edit here that meets a delete elsewhere restores the script. Nothing is lost.
4. `scripts_changed`, `scripts_lagged`, reconnecting, coming online or back to the foreground → compare and fetch.

**Migration from localStorage.** Before this API the web app kept scripts in `candela.pine.v1` (`{ version: 1, scripts: [{ id, name, source, created, updated }], charts }`). On the first sign-in (under a Web Lock, so one tab does it) those scripts are copied into the user's cache as unsynced scripts and removed from `candela.pine.v1`, which keeps only the chart's indicators. The sync then uploads them with their own ids and `If-Match: "0"`; a script already on the server with the same text (a retried upload) is adopted, other text becomes a conflict copy. The per-user cache is `candela.pine.scripts.v1.<userId>` (`@<server>` appended for a server other than the page's origin).

### Importing files (web app)

Settings > Import saves many `.pine`/`.txt` files at once with the ordinary `PUT /scripts/{id}` (`apps/web/src/import/scripts.ts`). A script is named after its declared title, else its file, made unique and at most 100 characters. Scripts that do not compile are saved too and listed with their first error. Files with the same text as a script the user has, or as an earlier file, are skipped (line endings and trailing blank lines do not count). Files over 256 KiB and scripts beyond the limit of 500 are listed and not saved.

## Libraries

| Request | Success |
|---|---|
| `POST /scripts/{id}/library-versions` + `If-Match` (the script version) | `200 LibraryVersion`: the new version |
| `GET /libraries` | `200 { libraries: Library[] }`: the user's own and other users' published libraries, sorted by owner then name |
| `GET /libraries/{owner}/{name}` | `200 { library, versions }` (newest first, without sources) |
| `PATCH /libraries/{owner}/{name}` `{ published }` | `200 Library` (owner only) |
| `GET /libraries/{owner}/{name}/{version}` | `200 LibraryVersion` (with `source`) |
| `POST /libraries/resolve` `{ imports?: string[], source?: string }` | `200 { libraries: [{ path, source }], errors: [{ path, message }] }` |

```json
{
  "owner": "alice", "name": "Geo", "version": 2, "path": "alice/Geo/2",
  "source": "//@version=6\nlibrary(\"Geo\")\n…",
  "created_at": 1765173600123,
  "exports": [{ "kind": "function", "name": "mid", "signature": "mid(float a, float b)", "doc": "Midpoint of two values." }]
}
```

- **Publishing** takes the script's stored source (`If-Match` must be its current version: save first). The script must be a `library()` with a valid title and compile with its own imports (one `422` field error per diagnostic, `line:column: message`), and differ from the latest version (`unchanged since version N`). The library name is the title; the first publish creates version 1, every later one `latest + 1`. Limits: 100 libraries per user, 1000 versions per library (`422 limit_reached`).
- **Versions are immutable**: nothing can change them (the database refuses updates), so an import path always means the same source. Clients may cache version sources forever.
- **Who can import:** the owner always; other users of the server only while the library is **published** (one flag for all its versions). Unpublished libraries of others answer `404` and resolve to `not found, or not published by its owner`, so their existence is not revealed. `{owner}` is matched case-insensitively.
- **Resolve** follows imports transitively (a library may import other libraries), dependencies first, at most 64 libraries and 32 paths per request. Paths that are malformed → `422`; paths that cannot be imported come back in `errors`.

### Alerts

Pine alerts ([api-alerts.md](api-alerts.md)) resolve their imports on the server when the condition is saved, as the alert's owner may see them, and store the sources with the alert (`AlertView.libraries` lists the paths). The alert keeps working, and can be edited, after a library is unpublished; a new alert (or a condition that adds an import) needs the library to be importable at that time. A path that cannot be imported → `422` with `field: "condition.source"`.

### Client use (web app)

`apps/web/src/pine/libraries.ts`: before compiling, `ensureLibraries` reads the source's imports (`pineImports` from candela-wasm), resolves unknown paths with `POST /libraries/resolve`, caches the sources (memory and `candela.pine.libraries.v1`, per server) and hands all of them to the engine with `setPineLibraries`. The editor offers paths after `import` from `GET /libraries`, and a library script gets "Publish new version" and a "Published" switch.

## Community scripts

Users publish indicators and strategies to everyone on the same server. Published scripts are **always open source** (owner's decision): every signed-in user can list them, read the code, add one to a chart and copy it. There is no private or protected mode.

| Request | Success |
|---|---|
| `PUT /scripts/{id}/publication` `{ title, description? }` + `If-Match` (the script version) | `200 CommunityScript`: published, or published again |
| `GET /scripts/{id}/publication` | `200 CommunityScript`: the user's own publication, also after unpublishing (`published: false`, empty `source`); `404` when never published |
| `DELETE /scripts/{id}/publication` | `200 CommunityScript` with `published: false` |
| `GET /community/scripts?query&ids&limit&offset` | `200 { scripts: CommunityScriptSummary[], total }` |
| `GET /community/scripts/{id}` | `200 CommunityScript` (with `source`); `404` when not published (any more) |

```json
{
  "id": "0b0f7c4e-7c0a-4a53-8a55-6c0f3f1f0d11",
  "title": "Range Filter",
  "description": "Trend by a smoothed range.",
  "author": "alice",
  "kind": "indicator",
  "version": 2,
  "created_at": 1765152000000,
  "updated_at": 1765173600123,
  "mine": true,
  "script_id": "6f1c2a7e-3b9d-4d55-9a49-0d1e6c1b2f10",
  "published": true,
  "source": "//@version=6\nindicator(\"Range Filter\")\n…"
}
```

- The summary has no `source` and no `published`. `script_id` is sent to the author only. The author appears by username; no email or other account data is in any response.
- **Publishing** copies the script's stored source (`If-Match` must be its current version: save first). The script must declare `indicator()` or `strategy()` (libraries use [library versions](#libraries)), and compile; every library it imports must be **published**, since other users could not load it otherwise. Failures → `422` on `source`, one field error per diagnostic (`line:column: message`). Editing or deleting the script afterwards changes nothing for others.
- **Versions**: publishing changed source, or publishing after unpublishing, makes `version` grow by one; publishing the same source only changes the title and description. The server keeps the newest source only.
- **Only the author** can publish and unpublish: both address the author's own script id. They also work through `DELETE` after the script itself was deleted.
- **Unpublishing** removes the entry and its source from the server's community list. Charts and alerts that use the script have their own copy of the source and keep working.
- **List**: last published first; `query` finds text in the title, description or author's username (case-insensitive, at most 100 characters, no wildcards), title matches first. `ids` (comma-separated, at most 100) returns only those, e.g. to look for newer versions. `limit` 1–100 (default 30), `offset` up to 100 000.
- Limits: title 1–100 characters, description at most 2000 (plain text; show it as text, never as markup), source as for scripts (256 KiB), 100 published scripts per user (`422 limit_reached`).

### Client use (web app)

`apps/web/src/pine/community.ts`. An indicator added from the community is stored on the chart with its source and `community: { id, version, title, author }`, so nothing the author does later changes it. The app asks `GET /community/scripts?ids=…` for the ones on the chart (on sign-in, when the chart's list changes and when the app returns to the foreground, at most every 10 minutes) and offers "Update to version N" when a newer version exists; only the user's click replaces the source.
