import { describe, expect, it } from "vitest";
import { decode, detect, MAX_BYTES, readFiles } from "./files";

const kind = (name: string, text: string, size = text.length) => detect(name, text, size);
const HISTORY =
  "Symbol,Side,Type,Quantity,Limit price,Stop price,Fill price,Status,Commission,Placing time,Closing time,Order ID\n" +
  "NASDAQ:AAPL,Buy,Market,1,,,190.5,Filled,,2026-01-05 10:00:00,2026-01-05 10:00:01,1\n";

describe("detect", () => {
  it("tells watchlists from scripts by the text, both are .txt", () => {
    expect(kind("a.txt", "###Crypto,BINANCE:BTCUSDT,NASDAQ:AAPL")).toEqual({
      kind: "watchlist",
    });
    expect(kind("a.txt", "NASDAQ:AAPL")).toEqual({ kind: "watchlist" });
    expect(kind("a.txt", "NYSE:BRK.B\nCME_MINI:NQ1!\n???\n")).toEqual({
      kind: "watchlist",
    });
    expect(kind("a.txt", '//@version=6\nindicator("A")\nplot(close)')).toEqual({
      kind: "script",
    });
    expect(kind("a.txt", 'strategy("A", overlay = true)')).toEqual({ kind: "script" });
  });

  it("takes every .pine file as a script, also a broken one", () => {
    expect(kind("x.pine", "NASDAQ:AAPL")).toEqual({ kind: "script" });
    expect(kind("x.PINE", "whatever(")).toEqual({ kind: "script" });
  });

  it("finds the order history with any delimiter, also saved as .txt", () => {
    expect(kind("orders.csv", HISTORY)).toEqual({ kind: "history" });
    expect(kind("orders.csv", HISTORY.replaceAll(",", ";"))).toEqual({ kind: "history" });
    expect(kind("orders.txt", HISTORY.replaceAll(",", "\t"))).toEqual({
      kind: "history",
    });
    // Another export: the server says which one is needed.
    expect(kind("balance.csv", "Time,Balance before,Balance after\n")).toEqual({
      kind: "history",
    });
  });

  it("reads a watchlist saved as .csv", () => {
    expect(kind("list.csv", "NASDAQ:AAPL,NASDAQ:MSFT")).toEqual({ kind: "watchlist" });
  });

  it("refuses empty, binary, unknown and too large files", () => {
    expect(kind("a.txt", " \n")).toEqual({ error: "The file is empty" });
    expect(kind("a.txt", "a\0b")).toEqual({ error: "Not a text file" });
    expect(kind("a.txt", "Dear diary, today was fine.")).toEqual({
      error: "Neither a watchlist, an order history nor a Pine script",
    });
    expect(kind("a.pine", "x", MAX_BYTES.script + 1)).toEqual({
      error: "Larger than 256 KB, too large for a script",
    });
    expect(kind("a.txt", "NASDAQ:AAPL", MAX_BYTES.watchlist + 1)).toHaveProperty("error");
  });
});

describe("decode", () => {
  it("reads UTF-8 and UTF-16 with a byte order mark", () => {
    expect(decode(new TextEncoder().encode("\ufeffa,ł"))).toBe("a,ł");
    expect(decode(new Uint8Array([0xff, 0xfe, 0x61, 0, 0x42, 0x01]))).toBe("ał");
    expect(decode(new Uint8Array([0xfe, 0xff, 0, 0x61, 0x01, 0x42]))).toBe("ał");
  });
});

describe("readFiles", () => {
  it("keeps the good files when others are bad", async () => {
    const got = await readFiles([
      new File(["NASDAQ:AAPL"], "list.txt"),
      new File([""], "empty.txt"),
      new File([HISTORY], "orders.csv"),
    ]);
    expect(got.ok.map((f) => [f.name, f.kind])).toEqual([
      ["list.txt", "watchlist"],
      ["orders.csv", "history"],
    ]);
    expect(got.bad).toEqual([{ name: "empty.txt", error: "The file is empty" }]);
  });
});
