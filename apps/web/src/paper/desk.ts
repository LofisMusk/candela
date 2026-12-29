// Where the ticket, the account view and the chart's lines trade: the selected paper
// account on the server, or during a bar replay the practice account. Components keep the
// desk they were made with (`<Show keyed>`), so an order meant for one cannot go to the
// other when a replay starts or ends.
import type {
  PaperAccount,
  PaperFill,
  PaperOrder,
  PaperOrderModify,
  PaperPlaceOrder,
} from "../api/types";
import { screenshotTime } from "../chart/screenshot";
import { replay } from "../chart/replay";
import { quotes } from "../market/quotes";
import { formatTime } from "./format";
import { practice } from "./practiceStore";
import * as live from "./store";

export interface TradingDesk {
  /** The practice account of a bar replay. */
  replay: boolean;
  account(): PaperAccount | undefined;
  /** The last price of `symbol` that this desk may know. */
  last(symbol: string): number | undefined;
  /** `journal` is for the server only: a replay keeps no journal. */
  placeOrder(accountId: string, order: PaperPlaceOrder): Promise<PaperOrder>;
  modifyOrder(
    accountId: string,
    orderId: number,
    change: PaperOrderModify,
  ): Promise<PaperOrder>;
  cancelOrder(accountId: string, orderId: number): Promise<void>;
  closePosition(accountId: string, symbol: string): Promise<unknown>;
  fills(): { items: readonly PaperFill[]; loaded: boolean; error?: string } | undefined;
  /** How this desk writes times: local ones, in a replay UTC like the replay's own. */
  time(ms: number): string;
}

const liveDesk: TradingDesk = {
  replay: false,
  account: live.selectedAccount,
  last: (symbol) => quotes[symbol]?.last,
  placeOrder: live.placeOrder,
  modifyOrder: live.modifyOrder,
  cancelOrder: live.cancelOrder,
  closePosition: live.closePosition,
  fills: () => live.fillHistory(live.selectedAccount()?.id),
  time: formatTime,
};

const practiceDesk: TradingDesk = {
  replay: true,
  account: practice.account,
  last: (symbol) => {
    const last = practice.last();
    return last?.symbol === symbol ? Number(last.price) : undefined;
  },
  // async: what the engine refuses becomes a rejection, as from the server.
  placeOrder: async (id, { journal: _, ...order }) => practice.placeOrder(id, order),
  modifyOrder: async (id, orderId, change) => practice.modifyOrder(id, orderId, change),
  cancelOrder: async (id, orderId) => practice.cancelOrder(id, orderId),
  closePosition: async (id, symbol) => practice.closePosition(id, symbol),
  fills: () => ({ items: practice.fills(), loaded: true }),
  time: screenshotTime,
};

/** The desk to trade at now; undefined while the start of a replay is being picked. */
export function currentDesk(): TradingDesk | undefined {
  if (replay.time() !== undefined) return practiceDesk;
  return replay.active() ? undefined : liveDesk;
}
