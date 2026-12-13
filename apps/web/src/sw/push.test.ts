import { describe, expect, it } from "vitest";
import { inAppPath, notificationTarget, parsePushPayload } from "./push";

const ORIGIN = "https://candela.example.com";

describe("parsePushPayload", () => {
  it("reads the server's payload", () => {
    expect(
      parsePushPayload({
        title: "BINANCE:BTCUSDT crossed 100000",
        body: "Price 100012.5 crossed above 100000 on 1m",
        url: "/?symbol=BINANCE:BTCUSDT",
        tag: "alert-1",
      }),
    ).toEqual({
      title: "BINANCE:BTCUSDT crossed 100000",
      body: "Price 100012.5 crossed above 100000 on 1m",
      url: "/?symbol=BINANCE:BTCUSDT",
      tag: "alert-1",
    });
  });

  it("falls back for missing or odd fields", () => {
    expect(parsePushPayload({ body: "x", url: 5, tag: "" })).toEqual({
      title: "Candela",
      body: "x",
    });
    expect(parsePushPayload("plain text")).toEqual({
      title: "Candela",
      body: "plain text",
    });
    expect(parsePushPayload(null)).toEqual({ title: "Candela", body: "" });
  });
});

describe("notificationTarget", () => {
  it("resolves paths against the app origin", () => {
    expect(notificationTarget("/?symbol=X", ORIGIN)).toBe(`${ORIGIN}/?symbol=X`);
    expect(notificationTarget("settings/notifications", ORIGIN)).toBe(
      `${ORIGIN}/settings/notifications`,
    );
  });

  it("keeps absolute http(s) URLs", () => {
    expect(notificationTarget("https://other.example/a", ORIGIN)).toBe(
      "https://other.example/a",
    );
  });

  it("opens the start page for anything else", () => {
    expect(notificationTarget(undefined, ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("javascript:alert(1)", ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("data:text/html,x", ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("http://[bad", ORIGIN)).toBe(`${ORIGIN}/`);
  });
});

describe("inAppPath", () => {
  it("routes same-origin targets inside the app", () => {
    expect(inAppPath(`${ORIGIN}/a?b=1#c`, ORIGIN)).toBe("/a?b=1#c");
    expect(inAppPath("https://other.example/a", ORIGIN)).toBeNull();
  });
});
