// The practice account of the bar replay (one per page), wired to the replay, the symbol
// of the chart that leads it and the user's settings. See practice.ts.
import { createEffect, createMemo, createRoot } from "solid-js";
import { api } from "../api";
import type { PaperAccountConfig } from "../api/types";
import { currentUser } from "../auth/session";
import { showNotice } from "../chart/notice";
import { replay, replayChart } from "../chart/replay";
import { signOf } from "./decimal";
import { DEFAULT_CONFIG, PracticeControl } from "./practice";
import { loadAccounts, selectedAccount } from "./store";

export const practice = new PracticeControl(
  {
    time: replay.time,
    symbol: () => replayChart().symbol(),
    covers: (time) => replay.covers(time),
  },
  showNotice,
);
replay.watch({
  moving: (to, from, go) => practice.moving(to, from, go),
  ended: () => practice.ended(),
});

createRoot(() => {
  // The selected paper account lends its settings and balance; only a copy is used.
  createEffect(() => {
    if (replay.active() && currentUser()) void loadAccounts();
  });
  const config = createMemo((): string => {
    const acc = selectedAccount();
    if (!acc) return JSON.stringify(DEFAULT_CONFIG);
    const { balance } = acc.summary;
    const copy: PaperAccountConfig = { ...acc.config };
    if (signOf(balance) > 0) copy.starting_balance = balance;
    return JSON.stringify(copy);
  });
  createEffect(() => practice.configure(JSON.parse(config()) as PaperAccountConfig));
});

// Another user must not see these trades.
api.onSession((user) => {
  if (user === null) practice.discard();
});
