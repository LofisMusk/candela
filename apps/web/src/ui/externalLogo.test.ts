import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ELBSTREAM,
  ImageCheck,
  externalLogo,
  isExternal,
  logoQuery,
} from "./externalLogo";

const URL = "https://api.elbstream.com/logos/symbol/AAPL?exchange=NASDAQ&size=128";

describe("externalLogo", () => {
  it("takes Elbstream addresses only", () => {
    expect(externalLogo({ url: URL, source: "elbstream" })).toBe(URL);
    for (const answer of [
      null,
      {},
      "x",
      { url: URL },
      { url: URL, source: "other" },
      { url: 5, source: "elbstream" },
      { url: "https://api.elbstream.com.evil.example/x", source: "elbstream" },
      { url: "http://api.elbstream.com/x", source: "elbstream" },
    ])
      expect(externalLogo(answer)).toBeUndefined();
  });

  it("tells them from the server's own images", () => {
    expect(isExternal(URL)).toBe(true);
    expect(isExternal("data:image/png;base64,AAAA")).toBe(false);
  });

  it("credits with their wording", () => {
    expect(ELBSTREAM).toMatchObject({
      href: "https://elbstream.com/logos",
      text: "Logos by Elbstream",
    });
  });
});

describe("logoQuery", () => {
  it("names the exchange of bare US tickers", () => {
    expect(logoQuery("YAHOO:SAN", "NYQ")).toBe("symbol=YAHOO%3ASAN&exchange=NYQ");
    expect(logoQuery("ALPACA:BRK.B", "NYSE")).toBe("symbol=ALPACA%3ABRK.B&exchange=NYSE");
  });

  it("asks the same for everyone else, whatever is known", () => {
    for (const symbol of [
      "NASDAQ:AAPL",
      "BINANCE:BTCUSDT",
      "YAHOO:BTC-USD",
      "YAHOO:7203.T",
      "YAHOO:GC=F",
      "COMEX:GC1!",
    ])
      expect(logoQuery(symbol, "X")).toBe(logoQuery(symbol));
    expect(logoQuery("YAHOO:SAN")).toBe("symbol=YAHOO%3ASAN");
  });
});

describe("ImageCheck", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("loads an address once", async () => {
    const load = vi.fn(() => Promise.resolve());
    const images = new ImageCheck(load);
    expect(images.ready("a")).toBe(false);
    expect(await Promise.all([images.check("a"), images.check("a")])).toEqual([
      true,
      true,
    ]);
    expect(await images.check("a")).toBe(true);
    expect(images.ready("a")).toBe(true);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("leaves a missing picture alone for a while", async () => {
    const load = vi.fn(() => Promise.reject(new Error("404")));
    const images = new ImageCheck(load, 1000);
    expect(await images.check("a")).toBe(false);
    expect(await images.check("a")).toBe(false);
    expect(images.ready("a")).toBe(false);
    expect(load).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1000);
    await images.check("a");
    expect(load).toHaveBeenCalledTimes(2);
  });
});
