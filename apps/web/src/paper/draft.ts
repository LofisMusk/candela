// The order ticket's draft on the chart: while a ticket is open, its entry price
// (limit/stop), take profit and stop loss show as faint "preview" trading lines
// that can be dragged to set the ticket's fields precisely. A market ticket shows
// a preview entry at the last price; dragging out of it (like out of a position)
// turns on a take profit or stop loss at that price. The "×" of a draft TP/SL turns
// it off. Nothing is sent to the server until the ticket is submitted.
//
// `draftLines` and `draftEdit` are pure (tested); the open ticket publishes its
// state with `publishTicketDraft` and `linesSync.ts` draws and routes the lines.
import { createSignal } from "solid-js";
import type { PaperOrderKind, PaperSide } from "../api/types";
import type { TradingLineEvent, TradingLineJson } from "./lines";

export type DraftField = "limit" | "stop" | "tp" | "sl";

/** What the open ticket shows, as numbers (undefined = empty, invalid or off). */
export interface TicketDraft {
  symbol: string;
  side: PaperSide;
  kind: PaperOrderKind["type"];
  qty: number;
  limit?: number;
  stop?: number;
  /** Take profit, when its box is ticked. */
  tp?: number;
  /** Stop loss, when its box is ticked. */
  sl?: number;
  /** Last price: the market entry and the reference for its TP/SL P&L. */
  last?: number;
}

/** A field change the chart asks the ticket for (`price: undefined` = turn off). */
export interface DraftEdit {
  field: DraftField;
  price?: number;
}

const DRAFT = "draft:";
export const DRAFT_ENTRY = `${DRAFT}entry`;
const draftId = (f: DraftField) => `${DRAFT}${f}`;

export const isDraftLine = (id: string) => id.startsWith(DRAFT);

const FIELDS: readonly DraftField[] = ["limit", "stop", "tp", "sl"];
const fieldOf = (id: string): DraftField | undefined =>
  FIELDS.find((f) => draftId(f) === id);

const valid = (v: number | undefined): v is number =>
  v !== undefined && Number.isFinite(v) && v > 0;

/** The price the order would fill around: limit, stop, or the last trade. */
export function entryPrice(d: TicketDraft): number | undefined {
  switch (d.kind) {
    case "limit":
    case "stop_limit":
      return valid(d.limit) ? d.limit : undefined;
    case "stop":
      return valid(d.stop) ? d.stop : undefined;
    default:
      return valid(d.last) ? d.last : undefined;
  }
}

/** The preview lines of a ticket draft for the chart's `symbol`. */
export function draftLines(
  d: TicketDraft | undefined,
  symbol: string,
): TradingLineJson[] {
  if (!d || d.symbol !== symbol) return [];
  const qty = d.qty > 0 ? d.qty : 0;
  const S = d.side.toUpperCase();
  const lines: TradingLineJson[] = [];
  const entry = (id: string, price: number | undefined, label: string) => {
    if (valid(price))
      lines.push({
        id,
        kind: "order",
        side: d.side,
        price,
        qty,
        label,
        draggable: true,
        preview: true,
      });
  };
  switch (d.kind) {
    case "limit":
      entry(draftId("limit"), d.limit, `${S} LMT`);
      break;
    case "stop":
      entry(draftId("stop"), d.stop, `${S} STP`);
      break;
    case "stop_limit":
      entry(draftId("stop"), d.stop, `${S} STP`);
      entry(draftId("limit"), d.limit, `${S} LMT`);
      break;
    case "market":
      // Drawn like a position: dragging out of it previews a TP or SL.
      if (valid(d.last))
        lines.push({
          id: DRAFT_ENTRY,
          kind: "position",
          side: d.side,
          price: d.last,
          qty,
          label: `${S} MKT`,
          draggable: true,
          preview: true,
        });
      break;
  }
  const from = entryPrice(d);
  const exit: PaperSide = d.side === "buy" ? "sell" : "buy";
  const leg = (f: "tp" | "sl", price: number | undefined) => {
    if (valid(price))
      lines.push({
        id: draftId(f),
        kind: f === "tp" ? "takeProfit" : "stopLoss",
        side: exit,
        price,
        qty,
        draggable: true,
        cancellable: true,
        preview: true,
        ...(from !== undefined && qty > 0 ? { pnlFrom: from } : {}),
      });
  };
  leg("tp", d.tp);
  leg("sl", d.sl);
  return lines;
}

/** What a chart event on a draft line asks the ticket to change. */
export function draftEdit(e: TradingLineEvent): DraftEdit | undefined {
  if (e.type === "createBracket") {
    if (e.id !== DRAFT_ENTRY) return undefined;
    return { field: e.kind === "takeProfit" ? "tp" : "sl", price: e.price };
  }
  const field = fieldOf(e.id);
  if (!field) return undefined;
  if (e.type === "move") return { field, price: e.price };
  // "×" exists only on TP/SL.
  return field === "tp" || field === "sl" ? { field } : undefined;
}

// The open ticket (at most one: the desktop panel or the phone sheet).
interface Owner {
  draft: TicketDraft | undefined;
  apply: (edit: DraftEdit) => void;
}
const [owner, setOwner] = createSignal<Owner>();

/** The open ticket's draft, if any. */
export const ticketDraft = () => owner()?.draft;

/**
 * Publishes a ticket's draft; returns the function that withdraws it (only if
 * no other ticket took over since).
 */
export function publishTicketDraft(
  draft: TicketDraft | undefined,
  apply: (edit: DraftEdit) => void,
): () => void {
  const me: Owner = { draft, apply };
  setOwner(me);
  return () => {
    if (owner() === me) setOwner(undefined);
  };
}

/** Carries out a chart event on a draft line; false if the ticket is gone. */
export function applyDraftEvent(e: TradingLineEvent): boolean {
  const o = owner();
  const edit = draftEdit(e);
  if (!o || !edit) return false;
  o.apply(edit);
  return true;
}
