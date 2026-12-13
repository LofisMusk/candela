import { describe, expect, it } from "vitest";
import { toBase64Url } from "../auth/webauthn";
import {
  clearDevice,
  keysMatch,
  loadDevice,
  PUSH_STORAGE_KEY,
  pushCapability,
  saveDevice,
  subscriptionInput,
  type PushEnv,
} from "./push";

const env = (over: Partial<PushEnv> = {}): PushEnv => ({
  secure: true,
  hasServiceWorker: true,
  hasPushManager: true,
  hasNotification: true,
  ios: false,
  standalone: false,
  ...over,
});

describe("pushCapability", () => {
  it("is supported in a capable secure browser", () => {
    expect(pushCapability(env())).toBe("supported");
  });
  it("needs a secure context", () => {
    expect(pushCapability(env({ secure: false }))).toBe("insecure");
  });
  it("asks iOS Safari tabs to add the app to the Home Screen", () => {
    expect(pushCapability(env({ ios: true, hasPushManager: false }))).toBe("ios-install");
    expect(pushCapability(env({ ios: true, standalone: true }))).toBe("supported");
  });
  it("reports missing APIs (iOS before 16.4, old browsers)", () => {
    expect(
      pushCapability(env({ ios: true, standalone: true, hasPushManager: false })),
    ).toBe("unsupported");
    expect(pushCapability(env({ hasServiceWorker: false }))).toBe("unsupported");
    expect(pushCapability(env({ hasNotification: false }))).toBe("unsupported");
  });
});

describe("keysMatch", () => {
  const key = new Uint8Array(65).map((_, i) => i + 1);
  it("compares the subscription's key with the server's base64url key", () => {
    expect(keysMatch(key.buffer, toBase64Url(key))).toBe(true);
    const other = key.slice();
    other[64] = 0;
    expect(keysMatch(other.buffer, toBase64Url(key))).toBe(false);
    expect(keysMatch(key.slice(0, 64).buffer, toBase64Url(key))).toBe(false);
  });
  it("is false without a key or with a broken one", () => {
    expect(keysMatch(null, toBase64Url(key))).toBe(false);
    expect(keysMatch(key.buffer, "not base64!")).toBe(false);
  });
});

describe("subscriptionInput", () => {
  it("builds the registration body from toJSON()", () => {
    expect(
      subscriptionInput(
        {
          endpoint: "https://push.example/abc",
          expirationTime: null,
          keys: { p256dh: "P", auth: "A" },
        },
        "Chrome on Mac",
      ),
    ).toEqual({
      kind: "web_push",
      endpoint: "https://push.example/abc",
      keys: { p256dh: "P", auth: "A" },
      label: "Chrome on Mac",
    });
  });
  it("cuts the label to 100 characters", () => {
    const body = subscriptionInput(
      { endpoint: "https://e", keys: { p256dh: "P", auth: "A" } },
      "x".repeat(150),
    );
    expect(body.label).toHaveLength(100);
  });
  it("refuses an incomplete subscription", () => {
    expect(() => subscriptionInput({ endpoint: "https://e" }, "x")).toThrow();
    expect(() => subscriptionInput({ keys: { p256dh: "P", auth: "A" } }, "x")).toThrow();
  });
});

describe("device record", () => {
  const memory = () => {
    const m = new Map<string, string>();
    return {
      getItem: (k: string) => m.get(k) ?? null,
      setItem: (k: string, v: string) => void m.set(k, v),
      removeItem: (k: string) => void m.delete(k),
      raw: m,
    };
  };
  it("round-trips and clears", () => {
    const kv = memory();
    expect(loadDevice(kv)).toBeNull();
    saveDevice({ userId: "u1", id: "s1" }, kv);
    expect(loadDevice(kv)).toEqual({ userId: "u1", id: "s1" });
    clearDevice(kv);
    expect(loadDevice(kv)).toBeNull();
  });
  it("ignores corrupt or foreign data", () => {
    const kv = memory();
    kv.raw.set(PUSH_STORAGE_KEY, "{not json");
    expect(loadDevice(kv)).toBeNull();
    kv.raw.set(PUSH_STORAGE_KEY, JSON.stringify({ userId: 1, id: "s" }));
    expect(loadDevice(kv)).toBeNull();
  });
});
