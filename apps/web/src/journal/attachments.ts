// Journal attachments (docs/api-paper.md#attachments): REST calls, the checks
// the UI runs before uploading, and readable messages for the server's limit
// errors. Downloads need the bearer token, so images are fetched as blobs and
// shown through `blob:` URLs that the component revokes.
import { api, isApiError } from "../api";
import type { JournalAttachment, JournalAttachmentUsage } from "../api/types";

const entryPath = (entryId: string) =>
  `/api/v1/journal/entries/${encodeURIComponent(entryId)}/attachments`;

export const attachmentPath = (a: Pick<JournalAttachment, "entry_id" | "id">) =>
  `${entryPath(a.entry_id)}/${encodeURIComponent(a.id)}`;

export const getUsage = () =>
  api.request<JournalAttachmentUsage>("get", "/api/v1/journal/attachments/usage");

export function uploadAttachment(entryId: string, file: Blob, name: string) {
  const form = new FormData();
  form.append("file", file, name);
  return api.request<JournalAttachment>("post", entryPath(entryId), form);
}

export const deleteAttachment = (a: JournalAttachment) =>
  api.request<void>("delete", attachmentPath(a));

export const downloadAttachment = (a: JournalAttachment) => api.blob(attachmentPath(a));

/** Defaults from the server docs, used until `GET …/usage` answers. */
export const DEFAULT_LIMITS: JournalAttachmentUsage = {
  used_bytes: 0,
  quota_bytes: 1024 * 1024 * 1024,
  max_file_bytes: 10 * 1024 * 1024,
  max_per_entry: 20,
  content_types: ["image/png", "image/jpeg", "image/webp", "image/gif"],
};

/** `512 B`, `1.5 KB`, `10 MB`, `1 GB` (binary units, as the limits are). */
export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n < 1024) return `${Math.max(0, Math.round(n || 0))} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n;
  let i = -1;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const s = v >= 100 || Number.isInteger(v) ? v.toFixed(0) : v.toFixed(1);
  return `${s.replace(/\.0$/, "")} ${units[i]}`;
}

export interface FileLike {
  name: string;
  size: number;
  type: string;
}

export interface UploadPlan<F extends FileLike> {
  accepted: F[];
  /** One readable line per refused file (or for the batch). */
  refused: string[];
}

/**
 * Which of `files` can be uploaded to an entry that has `existing` attachments,
 * checked against the limits (the server checks again and detects the real type
 * from the bytes; this only spares obviously doomed uploads).
 */
export function planUpload<F extends FileLike>(
  files: readonly F[],
  existing: number,
  limits: JournalAttachmentUsage,
): UploadPlan<F> {
  const accepted: F[] = [];
  const refused: string[] = [];
  let room = Math.max(0, limits.max_per_entry - existing);
  let free = Math.max(0, limits.quota_bytes - limits.used_bytes);
  for (const f of files) {
    const name = f.name || "Pasted image";
    if (!limits.content_types.includes(f.type)) {
      refused.push(`${name}: only PNG, JPEG, WebP and GIF images can be attached.`);
    } else if (f.size === 0) {
      refused.push(`${name}: the file is empty.`);
    } else if (f.size > limits.max_file_bytes) {
      refused.push(
        `${name}: ${formatBytes(f.size)} is over the ${formatBytes(limits.max_file_bytes)} limit per file.`,
      );
    } else if (room === 0) {
      refused.push(
        `${name}: an entry can have at most ${limits.max_per_entry} attachments.`,
      );
    } else if (f.size > free) {
      refused.push(
        `${name}: not enough storage left (${formatBytes(free)} of ${formatBytes(limits.quota_bytes)} free).`,
      );
    } else {
      accepted.push(f);
      room--;
      free -= f.size;
    }
  }
  return { accepted, refused };
}

/** A readable message for an upload that failed on the server. */
export function uploadErrorText(
  err: unknown,
  name: string,
  limits: JournalAttachmentUsage,
) {
  const who = name || "Pasted image";
  if (!isApiError(err)) return `${who}: upload failed.`;
  switch (err.code) {
    case "too_large":
      return `${who}: over the ${formatBytes(limits.max_file_bytes)} limit per file.`;
    case "unsupported_type":
      return `${who}: not a PNG, JPEG, WebP or GIF image.`;
    case "quota_exceeded":
      return `${who}: your attachment storage is full (${formatBytes(limits.quota_bytes)}). Delete older attachments to make room.`;
    case "limit_reached":
      return `${who}: an entry can have at most ${limits.max_per_entry} attachments.`;
    case "validation_failed":
      return `${who}: the file is empty.`;
    case "not_found":
      return `${who}: the entry no longer exists.`;
    default:
      return `${who}: ${err.detail ?? err.message}`;
  }
}

/** Image files from a paste or drop (others are refused by `planUpload`). */
export function filesFrom(data: DataTransfer | null): File[] {
  if (!data) return [];
  if (data.files.length) return Array.from(data.files);
  const out: File[] = [];
  for (const item of Array.from(data.items)) {
    if (item.kind !== "file") continue;
    const f = item.getAsFile();
    if (f) out.push(f);
  }
  return out;
}

/** A name for a pasted image without one (`paste-20251214-093001.png`). */
export function pastedName(type: string, now = new Date()): string {
  const ext = type.split("/")[1]?.replace("jpeg", "jpg") ?? "png";
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  return `paste-${stamp}.${ext}`;
}
