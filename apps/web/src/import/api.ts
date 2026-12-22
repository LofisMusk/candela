// REST calls of the import page (docs/api-paper.md "Import").
import { api } from "../api";
import type { components } from "../api/schema";

type Schemas = components["schemas"];
export type WatchlistImport = Schemas["WatchlistImport"];
export type SkippedLine = Schemas["ImportSkippedLine"];
export type PaperImportRequest = Schemas["PaperImportRequest"];
export type PaperImportReport = Schemas["PaperImportReport"];
export type PaperImportResult = Schemas["PaperImportResult"];

export const previewWatchlist = (content: string) =>
  api.request<WatchlistImport>("post", "/api/v1/imports/watchlist", { content });
export const previewPaper = (body: PaperImportRequest) =>
  api.request<PaperImportReport>("post", "/api/v1/imports/paper/preview", body);
export const importPaper = (body: PaperImportRequest) =>
  api.request<PaperImportResult>("post", "/api/v1/imports/paper", body);
