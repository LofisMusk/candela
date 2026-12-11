// Cross-screen requests for the journal: "Add to journal" on a fill opens the
// entry editor wherever the journal lives (desktop bottom panel, phone screen).
import { createSignal } from "solid-js";
import type { JournalEntry, JournalEntryInput, PaperFill } from "../api/types";
import { splitSymbol } from "../market/format";
import { fillTitle, fillTrade } from "../paper/reducer";

export type JournalEditRequest =
  | { kind: "new"; prefill?: Partial<JournalEntryInput> }
  | { kind: "edit"; entry: JournalEntry };

const [journalEdit, setJournalEdit] = createSignal<JournalEditRequest | null>(null);
export { journalEdit };

/** Opens the entry editor (null closes it). */
export function openJournalEditor(req: JournalEditRequest | null): void {
  setJournalEdit(req);
}

/** Bumped after an entry was saved or deleted so lists reload. */
const [journalVersion, setJournalVersion] = createSignal(0);
export { journalVersion };
export const journalChanged = () => setJournalVersion((v) => v + 1);

/** "Add to journal" on a fill: a new entry linked to it, titled from it. */
export function journalFromFill(accountId: string, f: PaperFill): void {
  openJournalEditor({
    kind: "new",
    prefill: {
      account_id: accountId,
      fill_ids: [f.fill.id],
      symbol: f.fill.symbol,
      // The trade's direction, not the fill's: selling out of a long is "long".
      side: fillTrade(f.fill).long ? "long" : "short",
      title: fillTitle(f.fill, splitSymbol(f.fill.symbol).ticker),
    },
  });
}
