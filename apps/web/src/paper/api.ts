// REST calls for paper trading (docs/api-paper.md). Paths with ids are built
// here; `api.request` checks the response shape through the type parameter.
import { api } from "../api";
import type {
  PaperAccount,
  PaperAccountCreate,
  PaperAccountUpdate,
  PaperFillsPage,
  PaperOrder,
  PaperOrderModify,
  PaperOrderRequest,
} from "../api/types";

const base = "/api/v1/paper/accounts";
const acc = (id: string) => `${base}/${encodeURIComponent(id)}`;

export const listAccounts = () => api.request<PaperAccount[]>("get", base);
export const createAccount = (body: PaperAccountCreate) =>
  api.request<PaperAccount>("post", base, body);
export const updateAccount = (id: string, body: PaperAccountUpdate) =>
  api.request<PaperAccount>("patch", acc(id), body);
export const deleteAccount = (id: string) => api.request<void>("delete", acc(id));
export const resetAccount = (id: string, startingBalance?: string) =>
  api.request<PaperAccount>(
    "post",
    `${acc(id)}/reset`,
    startingBalance ? { starting_balance: startingBalance } : {},
  );
export const deposit = (id: string, amount: string, note?: string) =>
  api.request<PaperAccount>("post", `${acc(id)}/deposit`, { amount, note });
export const withdraw = (id: string, amount: string, note?: string) =>
  api.request<PaperAccount>("post", `${acc(id)}/withdraw`, { amount, note });

export const placeOrder = (id: string, order: PaperOrderRequest) =>
  api.request<PaperOrder>("post", `${acc(id)}/orders`, order);
export const modifyOrder = (id: string, orderId: number, body: PaperOrderModify) =>
  api.request<PaperOrder>("patch", `${acc(id)}/orders/${orderId}`, body);
export const cancelOrder = (id: string, orderId: number) =>
  api.request<void>("delete", `${acc(id)}/orders/${orderId}`);
export const closePosition = (id: string, symbol: string) =>
  api.request<PaperOrder>(
    "post",
    `${acc(id)}/positions/${encodeURIComponent(symbol)}/close`,
  );

export function listFills(
  id: string,
  q: { before?: number; limit?: number } = {},
): Promise<PaperFillsPage> {
  const params = new URLSearchParams();
  if (q.before !== undefined) params.set("before", String(q.before));
  if (q.limit !== undefined) params.set("limit", String(q.limit));
  const qs = params.size ? `?${params}` : "";
  return api.request<PaperFillsPage>("get", `${acc(id)}/fills${qs}`);
}
