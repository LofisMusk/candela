// REST calls for /api/v1/scripts, /api/v1/libraries and /api/v1/community
// (docs/api-scripts.md).
import { api } from "../api";
import { ApiError } from "../api/errors";
import type {
  CommunityPage,
  CommunityScript,
  Library,
  LibraryDetail,
  LibraryList,
  LibraryVersion,
  PublicationInput,
  Script,
  ScriptList,
} from "../api/types";
import type { ScriptsHttp, ServerScript } from "./sync";

const one = (id: string) => `/api/v1/scripts/${encodeURIComponent(id)}`;
const lib = (owner: string, name: string) =>
  `/api/v1/libraries/${encodeURIComponent(owner)}/${encodeURIComponent(name)}`;
const tag = (version: number) => ({ "If-Match": `"${version}"` });

const toServer = (s: Script): ServerScript => ({
  id: s.id,
  name: s.name,
  source: s.source,
  version: s.version,
  deleted: s.deleted,
  created_at: s.created_at,
  updated_at: s.updated_at,
});

/** The HTTP side of the scripts sync. */
export const scriptsHttp: ScriptsHttp = {
  async list() {
    const r = await api.request<ScriptList>("get", "/api/v1/scripts");
    return r.scripts.map((s) => ({ id: s.id, version: s.version, deleted: s.deleted }));
  },
  async get(id) {
    try {
      return toServer(await api.request<Script>("get", one(id)));
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) return undefined;
      throw e;
    }
  },
  async put(id, name, source, ifMatch) {
    return toServer(
      await api.request<Script>(
        "put",
        one(id),
        { name, source },
        { headers: tag(ifMatch) },
      ),
    );
  },
  async delete(id, ifMatch) {
    return toServer(
      await api.request<Script>("delete", one(id), undefined, { headers: tag(ifMatch) }),
    );
  },
};

/** Publishes the script's current server version as a new library version. */
export const publishLibraryVersion = (id: string, scriptVersion: number) =>
  api.request<LibraryVersion>("post", `${one(id)}/library-versions`, undefined, {
    headers: tag(scriptVersion),
  });

export const listLibraries = async (): Promise<Library[]> =>
  (await api.request<LibraryList>("get", "/api/v1/libraries")).libraries;

export const getLibrary = (owner: string, name: string) =>
  api.request<LibraryDetail>("get", lib(owner, name));

export const setLibraryPublished = (owner: string, name: string, published: boolean) =>
  api.request<Library>("patch", lib(owner, name), { published });

const publication = (id: string) => `${one(id)}/publication`;

/** Publishes the script's current server version to everyone on the server. */
export const publishScript = (
  id: string,
  scriptVersion: number,
  input: PublicationInput,
) =>
  api.request<CommunityScript>("put", publication(id), input, {
    headers: tag(scriptVersion),
  });

/** What is published from the user's own script (`404`: never published). */
export const getPublication = (id: string) =>
  api.request<CommunityScript>("get", publication(id));

export const unpublishScript = (id: string) =>
  api.request<CommunityScript>("delete", publication(id));

export function listCommunityScripts(q: {
  query?: string;
  ids?: string[];
  limit?: number;
  offset?: number;
}): Promise<CommunityPage> {
  const p = new URLSearchParams();
  if (q.query) p.set("query", q.query);
  if (q.ids) p.set("ids", q.ids.join());
  if (q.limit) p.set("limit", String(q.limit));
  if (q.offset) p.set("offset", String(q.offset));
  return api.request<CommunityPage>("get", `/api/v1/community/scripts?${p.toString()}`);
}

export const getCommunityScript = (id: string) =>
  api.request<CommunityScript>(
    "get",
    `/api/v1/community/scripts/${encodeURIComponent(id)}`,
  );
