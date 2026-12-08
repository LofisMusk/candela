import { describe, expect, it } from "vitest";
import {
  checkEmail,
  checkPassword,
  checkUsername,
  safeNext,
  tokenFromHash,
} from "./validate";

describe("field checks (mirror server/src/auth/validate.rs)", () => {
  it("emails", () => {
    for (const ok of ["a@b.co", " Trader@Example.com ", "x.y+z@sub.example.org"]) {
      expect(checkEmail(ok), ok).toBeUndefined();
    }
    for (const bad of ["", "a", "@b.co", "a@b", "a@.b", "a@b.", "a@@b.co", "a b@c.de"]) {
      expect(checkEmail(bad), bad).toBeDefined();
    }
    expect(checkEmail(`${"a".repeat(250)}@b.co`)).toBeDefined();
  });

  it("usernames", () => {
    for (const ok of ["abc", "trader_1", "A.b-c", "9lives", "x".repeat(32)]) {
      expect(checkUsername(ok), ok).toBeUndefined();
    }
    for (const bad of ["ab", "x".repeat(33), "_abc", ".abc", "ab c", "żółw", "a@b"]) {
      expect(checkUsername(bad), bad).toBeDefined();
    }
  });

  it("passwords count characters, not bytes", () => {
    expect(checkPassword("1234567")).toBeDefined();
    expect(checkPassword("12345678")).toBeUndefined();
    expect(checkPassword("ąęółżźćń")).toBeUndefined();
    expect(checkPassword("x".repeat(256))).toBeUndefined();
    expect(checkPassword("x".repeat(257))).toBeDefined();
  });
});

describe("tokenFromHash", () => {
  it("reads the token from emailed links", () => {
    expect(tokenFromHash("#token=abc-123_x")).toBe("abc-123_x");
    expect(tokenFromHash("token=abc")).toBe("abc");
    expect(tokenFromHash("#token=a%2Bb")).toBe("a+b");
    expect(tokenFromHash("")).toBeNull();
    expect(tokenFromHash("#token=")).toBeNull();
    expect(tokenFromHash("#other=1")).toBeNull();
  });
});

describe("safeNext", () => {
  it("keeps same-origin paths", () => {
    expect(safeNext("/")).toBe("/");
    expect(safeNext("/chart?symbol=BTCUSDT")).toBe("/chart?symbol=BTCUSDT");
  });

  it("rejects other origins and auth pages", () => {
    for (const bad of [
      null,
      undefined,
      "",
      "https://evil.example",
      "//evil.example",
      "/\\evil.example",
      "chart",
      "/login",
      "/login?next=/x",
      "/register",
    ]) {
      expect(safeNext(bad), String(bad)).toBe("/");
    }
  });
});
