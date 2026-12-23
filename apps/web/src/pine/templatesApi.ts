// REST calls for /api/v1/indicator-templates (docs/api-templates.md).
import { api } from "../api";
import type {
  IndicatorTemplate,
  IndicatorTemplateList,
  IndicatorTemplateSummary,
} from "../api/types";

const one = (id: string) => `/api/v1/indicator-templates/${encodeURIComponent(id)}`;
const tag = (version: number) => ({ "If-Match": `"${version}"` });

export const listTemplates = async (): Promise<IndicatorTemplateSummary[]> =>
  (await api.request<IndicatorTemplateList>("get", "/api/v1/indicator-templates"))
    .templates;

export const getTemplate = (id: string) => api.request<IndicatorTemplate>("get", one(id));

/** Version 0 creates; without `indicators` the stored ones stay (rename). */
export const putTemplate = (
  id: string,
  version: number,
  input: { name: string; indicators?: Record<string, unknown>[] },
) => api.request<IndicatorTemplate>("put", one(id), input, { headers: tag(version) });

export const deleteTemplate = (id: string, version: number) =>
  api.request<void>("delete", one(id), undefined, { headers: tag(version) });
