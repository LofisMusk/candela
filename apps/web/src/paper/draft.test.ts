import { describe, expect, it } from "vitest";
import {
  DRAFT_ENTRY,
  applyDraftEvent,
  draftEdit,
  draftLines,
  entryPrice,
  isDraftLine,
  publishTicketDraft,
  ticketDraft,
  type DraftEdit,
  type TicketDraft,
} from "./draft";

const SYM = "BINANCE:BTCUSDT";
const base: TicketDraft = { symbol: SYM, side: "buy", kind: "market", qty: 2, last: 100 };

describe("draftLines", () => {
  it("shows nothing for another symbol or without a draft", () => {
    expect(draftLines(undefined, SYM)).toEqual([]);
    expect(draftLines(base, "BINANCE:ETHUSDT")).toEqual([]);
  });

  it("market: a preview entry at the last price that TP/SL drag out of", () => {
    expect(draftLines(base, SYM)).toEqual([
      {
        id: DRAFT_ENTRY,
        kind: "position",
        side: "buy",
        price: 100,
        qty: 2,
        label: "BUY MKT",
        draggable: true,
        preview: true,
      },
    ]);
    expect(draftLines({ ...base, last: undefined }, SYM)).toEqual([]);
  });

  it("limit with TP and SL: exit-side legs with P&L from the limit price", () => {
    const lines = draftLines(
      { ...base, side: "sell", kind: "limit", limit: 110, tp: 90, sl: 115 },
      SYM,
    );
    expect(lines).toEqual([
      {
        id: "draft:limit",
        kind: "order",
        side: "sell",
        price: 110,
        qty: 2,
        label: "SELL LMT",
        draggable: true,
        preview: true,
      },
      {
        id: "draft:tp",
        kind: "takeProfit",
        side: "buy",
        price: 90,
        qty: 2,
        draggable: true,
        cancellable: true,
        preview: true,
        pnlFrom: 110,
      },
      {
        id: "draft:sl",
        kind: "stopLoss",
        side: "buy",
        price: 115,
        qty: 2,
        draggable: true,
        cancellable: true,
        preview: true,
        pnlFrom: 110,
      },
    ]);
  });

  it("stop limit: both entry prices; empty or invalid prices are skipped", () => {
    const ids = (d: TicketDraft) => draftLines(d, SYM).map((l) => l.id);
    expect(ids({ ...base, kind: "stop_limit", stop: 105, limit: 106 })).toEqual([
      "draft:stop",
      "draft:limit",
    ]);
    expect(ids({ ...base, kind: "stop", stop: 0, tp: Number.NaN, sl: 95 })).toEqual([
      "draft:sl",
    ]);
  });

  it("no quantity: legs show without P&L", () => {
    const sl = draftLines({ ...base, qty: 0, sl: 95 }, SYM).find(
      (l) => l.id === "draft:sl",
    );
    expect(sl?.qty).toBe(0);
    expect(sl?.pnlFrom).toBeUndefined();
  });
});

describe("entryPrice", () => {
  it("is the limit, the stop, or the last price", () => {
    expect(entryPrice({ ...base, kind: "limit", limit: 99 })).toBe(99);
    expect(entryPrice({ ...base, kind: "stop_limit", stop: 101, limit: 102 })).toBe(102);
    expect(entryPrice({ ...base, kind: "stop", stop: 101 })).toBe(101);
    expect(entryPrice(base)).toBe(100);
    expect(entryPrice({ ...base, kind: "limit" })).toBeUndefined();
  });
});

describe("draftEdit", () => {
  it("maps moves, cancels and drag-outs to ticket fields", () => {
    expect(draftEdit({ type: "move", id: "draft:limit", price: 98.5 })).toEqual({
      field: "limit",
      price: 98.5,
    });
    expect(draftEdit({ type: "move", id: "draft:sl", price: 95 })).toEqual({
      field: "sl",
      price: 95,
    });
    expect(draftEdit({ type: "cancel", id: "draft:tp" })).toEqual({ field: "tp" });
    expect(draftEdit({ type: "cancel", id: "draft:limit" })).toBeUndefined();
    expect(
      draftEdit({
        type: "createBracket",
        id: DRAFT_ENTRY,
        kind: "takeProfit",
        price: 104,
      }),
    ).toEqual({ field: "tp", price: 104 });
    expect(
      draftEdit({ type: "createBracket", id: DRAFT_ENTRY, kind: "stopLoss", price: 97 }),
    ).toEqual({ field: "sl", price: 97 });
    expect(draftEdit({ type: "move", id: "ord:5", price: 1 })).toBeUndefined();
    expect(isDraftLine("draft:tp") && !isDraftLine("ord:5")).toBe(true);
  });
});

describe("publishTicketDraft", () => {
  it("routes events to the open ticket and withdraws only its own draft", () => {
    const got: DraftEdit[] = [];
    const first = publishTicketDraft(base, (e) => got.push(e));
    expect(ticketDraft()).toBe(base);
    expect(applyDraftEvent({ type: "move", id: "draft:tp", price: 103 })).toBe(true);
    expect(got).toEqual([{ field: "tp", price: 103 }]);

    const other = { ...base, side: "sell" as const };
    const second = publishTicketDraft(other, () => {});
    first();
    expect(ticketDraft()).toBe(other);
    second();
    expect(ticketDraft()).toBeUndefined();
    expect(applyDraftEvent({ type: "cancel", id: "draft:tp" })).toBe(false);
  });
});
