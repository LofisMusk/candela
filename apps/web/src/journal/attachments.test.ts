import { describe, expect, it } from "vitest";
import { ApiError } from "../api";
import {
  DEFAULT_LIMITS,
  formatBytes,
  pastedName,
  planUpload,
  uploadErrorText,
} from "./attachments";

const MiB = 1024 * 1024;
const png = (name: string, size: number) => ({ name, size, type: "image/png" });

describe("formatBytes", () => {
  it("uses binary units", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(10 * MiB)).toBe("10 MB");
    expect(formatBytes(1024 * MiB)).toBe("1 GB");
    expect(formatBytes(150.4 * MiB)).toBe("150 MB");
  });
});

describe("planUpload", () => {
  it("accepts images within the limits", () => {
    const plan = planUpload([png("a.png", 100), png("b.png", 200)], 0, DEFAULT_LIMITS);
    expect(plan.accepted.map((f) => f.name)).toEqual(["a.png", "b.png"]);
    expect(plan.refused).toEqual([]);
  });

  it("refuses other types, empty and oversized files", () => {
    const plan = planUpload(
      [
        { name: "x.svg", size: 10, type: "image/svg+xml" },
        { name: "notes.pdf", size: 10, type: "application/pdf" },
        png("empty.png", 0),
        png("big.png", 11 * MiB),
      ],
      0,
      DEFAULT_LIMITS,
    );
    expect(plan.accepted).toEqual([]);
    expect(plan.refused).toEqual([
      "x.svg: only PNG, JPEG, WebP and GIF images can be attached.",
      "notes.pdf: only PNG, JPEG, WebP and GIF images can be attached.",
      "empty.png: the file is empty.",
      "big.png: 11 MB is over the 10 MB limit per file.",
    ]);
  });

  it("stops at 20 per entry, counting the ones already there", () => {
    const plan = planUpload([png("a", 1), png("b", 1), png("c", 1)], 18, DEFAULT_LIMITS);
    expect(plan.accepted.map((f) => f.name)).toEqual(["a", "b"]);
    expect(plan.refused).toEqual(["c: an entry can have at most 20 attachments."]);
  });

  it("checks the quota across the batch", () => {
    const limits = { ...DEFAULT_LIMITS, quota_bytes: 10 * MiB, used_bytes: 7 * MiB };
    const plan = planUpload([png("a", 2 * MiB), png("b", 2 * MiB)], 0, limits);
    expect(plan.accepted.map((f) => f.name)).toEqual(["a"]);
    expect(plan.refused).toEqual(["b: not enough storage left (1 MB of 10 MB free)."]);
  });
});

describe("uploadErrorText", () => {
  const err = (status: number, code: string) => new ApiError(status, code, code);
  it("explains the server's limit errors", () => {
    expect(uploadErrorText(err(413, "too_large"), "a.png", DEFAULT_LIMITS)).toBe(
      "a.png: over the 10 MB limit per file.",
    );
    expect(uploadErrorText(err(422, "quota_exceeded"), "a.png", DEFAULT_LIMITS)).toBe(
      "a.png: your attachment storage is full (1 GB). Delete older attachments to make room.",
    );
    expect(uploadErrorText(err(422, "limit_reached"), "", DEFAULT_LIMITS)).toBe(
      "Pasted image: an entry can have at most 20 attachments.",
    );
    expect(uploadErrorText(err(415, "unsupported_type"), "a.png", DEFAULT_LIMITS)).toBe(
      "a.png: not a PNG, JPEG, WebP or GIF image.",
    );
    expect(
      uploadErrorText(
        new ApiError(500, "internal", "Oops", [], undefined, "disk full"),
        "a.png",
        DEFAULT_LIMITS,
      ),
    ).toBe("a.png: disk full");
    expect(uploadErrorText(new Error("x"), "a.png", DEFAULT_LIMITS)).toBe(
      "a.png: upload failed.",
    );
  });
});

describe("pastedName", () => {
  it("stamps the local time and keeps the type", () => {
    const d = new Date(2025, 11, 14, 9, 30, 1);
    expect(pastedName("image/png", d)).toBe("paste-20251214-093001.png");
    expect(pastedName("image/jpeg", d)).toBe("paste-20251214-093001.jpg");
  });
});
