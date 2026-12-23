// REST calls for /api/v1/drawing-templates (docs/api-templates.md).
import { api } from "../api";
import type { DrawingTemplate, DrawingTemplateList } from "../api/types";
import type { DrawingSettings } from "./style";
import type { DrawingKind } from "./types";

const ALL = "/api/v1/drawing-templates";
const one = (id: string) => `${ALL}/${encodeURIComponent(id)}`;
const tag = (version: number) => ({ "If-Match": `"${version}"` });

export const listTemplates = async (kind: DrawingKind): Promise<DrawingTemplate[]> =>
  (await api.request<DrawingTemplateList>("get", `${ALL}?kind=${kind}`)).templates;

/** Version 0 creates; without `settings` the stored ones stay (rename). */
export const putTemplate = (
  id: string,
  version: number,
  input: { kind: DrawingKind; name: string; settings?: DrawingSettings },
) => api.request<DrawingTemplate>("put", one(id), input, { headers: tag(version) });

export const deleteTemplate = (id: string, version: number) =>
  api.request<void>("delete", one(id), undefined, { headers: tag(version) });
