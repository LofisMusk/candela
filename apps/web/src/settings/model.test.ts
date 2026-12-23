import { describe, expect, it } from "vitest";
import type { ProviderEntry } from "../api/types";
import {
  checkPasskeyName,
  databentoSpend,
  formatAgo,
  formatDate,
  providerHint,
  sectionId,
  splitProviders,
  upsertById,
  withoutId,
} from "./model";

describe("sectionId", () => {
  it("accepts known sections only", () => {
    expect(sectionId("security")).toBe("security");
    expect(sectionId("notifications")).toBe("notifications");
    expect(sectionId("import")).toBe("import");
    expect(sectionId("providers")).toBe("providers");
    expect(sectionId("nope")).toBeUndefined();
    expect(sectionId(undefined)).toBeUndefined();
  });
});

describe("checkPasskeyName", () => {
  it("needs 1–64 characters after trimming", () => {
    expect(checkPasskeyName("  ")).toBe("Enter a name");
    expect(checkPasskeyName(" MacBook ")).toBeUndefined();
    expect(checkPasskeyName("x".repeat(64))).toBeUndefined();
    expect(checkPasskeyName("x".repeat(65))).toBe("At most 64 characters");
  });
  it("counts characters, not UTF-16 units", () => {
    expect(checkPasskeyName("🔑".repeat(64))).toBeUndefined();
  });
});

describe("list helpers", () => {
  const a = { id: "a", n: 1 };
  const b = { id: "b", n: 2 };
  it("replaces in place or appends", () => {
    expect(upsertById([a, b], { id: "a", n: 9 })).toEqual([{ id: "a", n: 9 }, b]);
    expect(upsertById([a], b)).toEqual([a, b]);
  });
  it("removes by id", () => {
    expect(withoutId([a, b], "a")).toEqual([b]);
    expect(withoutId([a, b], "x")).toEqual([a, b]);
  });
});

describe("dates", () => {
  const now = new Date(2026, 11, 13, 12, 0, 0).getTime();
  it("formats a local date", () => {
    expect(formatDate(now)).toBe("13 Dec 2026");
  });
  it("formats how long ago", () => {
    expect(formatAgo(now - 30_000, now)).toBe("just now");
    expect(formatAgo(now - 5 * 60_000, now)).toBe("5 min ago");
    expect(formatAgo(now - 3 * 3600_000, now)).toBe("3 h ago");
    expect(formatAgo(now - 30 * 3600_000, now)).toBe("yesterday");
    expect(formatAgo(now - 4 * 86400_000, now)).toBe("4 days ago");
    expect(formatAgo(now - 10 * 86400_000, now)).toBe("3 Dec 2026");
    expect(formatAgo(now + 5000, now)).toBe("just now");
  });
});

describe("databentoSpend", () => {
  it("formats the month-to-date spend", () => {
    expect(
      databentoSpend({ enabled: true, budget_usd: 10, spent_usd: 2.4061, requests: 12 }),
    ).toBe("$2.41 of $10.00 · 12 requests");
    expect(
      databentoSpend({ enabled: true, budget_usd: 5, spent_usd: 0, requests: 1 }),
    ).toBe("$0.00 of $5.00 · 1 request");
  });
  it("says when Databento is off", () => {
    expect(
      databentoSpend({ enabled: false, budget_usd: 10, spent_usd: 0, requests: 0 }),
    ).toBe("Not configured");
  });
});

describe("providers", () => {
  const provider = (id: string, extra: Partial<ProviderEntry> = {}): ProviderEntry => ({
    id,
    name: id,
    available: true,
    accepts_keys: true,
    requires_keys: false,
    purpose: "market_data",
    key_kind: "pair",
    key_url: null,
    credentials: null,
    ...extra,
  });
  const key = {
    provider: "COINBASE",
    key_hint: "…1234",
    environment: "live" as const,
    updated_at: 0,
  };

  it("offers keys only where they do something, or are stored", () => {
    const list = [
      provider("BINANCE"),
      provider("ALPACA", { requires_keys: true }),
      provider("YAHOO", { accepts_keys: false }),
      provider("DATABENTO", { accepts_keys: false, available: false }),
      provider("COINBASE", { available: false }),
      provider("FINNHUB", { requires_keys: true, purpose: "earnings" }),
    ];
    const ids = (l: ProviderEntry[]) => l.map((p) => p.id);
    const { keyed, keyless } = splitProviders(list);
    expect(ids(keyed)).toEqual(["ALPACA", "FINNHUB"]);
    expect(ids(keyless)).toEqual(["BINANCE", "YAHOO"]);
    const stored = splitProviders([
      provider("COINBASE", { available: false, credentials: key }),
    ]);
    expect(ids(stored.keyed)).toEqual(["COINBASE"]);
  });

  it("says what a provider is for", () => {
    const finnhub = provider("FINNHUB", { requires_keys: true, purpose: "earnings" });
    expect(providerHint(finnhub)).toContain("calendar");
    expect(providerHint(provider("BINANCE"))).toBe("Works without a key");
  });
});
