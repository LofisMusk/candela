// Undo and redo of the app: one history (history.ts) for the drawings and the
// indicators on the chart. Their stores record what the user does (`recordStep`) and
// register how to change it (`registerDomain`). Kept in memory, per tab: a page reload
// or a sign-out ends it.
import { createEffect, createRoot, createSignal, on } from "solid-js";
import { currentUser } from "../auth/session";
import { showNotice } from "../chart/notice";
import type { Change } from "./changes";
import { History, type Direction, type Step } from "./history";

export interface Domain {
  /** Whether `step` concerns what is on the chart now (reactive). */
  shown: (step: Step) => boolean;
  /** Makes the changes as far as newer ones allow and returns what happened. */
  apply: (step: Step, changes: Change[]) => Change[];
  /** Records what the user did but the store has not seen yet. */
  flush?: () => void;
  /** Something is half done (reactive): undo drops that first. */
  unfinished?: () => boolean;
  drop?: () => void;
}

const history = new History();
const domains = new Map<string, Domain>();
const [version, setVersion] = createSignal(0);
const bump = () => setVersion((n) => n + 1);

export const registerDomain = (name: string, domain: Domain): void => {
  domains.set(name, domain);
};

const shown = (step: Step) => domains.get(step.domain)?.shown(step) ?? false;
const unfinished = () => [...domains.values()].find((d) => d.unfinished?.());

/** Adds a step the user just made; one without changes is ignored. */
export function recordStep(step: Step): void {
  history.record(step, shown);
  bump();
}

const label = (dir: Direction) => {
  version();
  return history.next(dir, shown)?.label;
};
/** What undo would take back ("move Trend line"); undefined: nothing. */
export const undoLabel = (): string | undefined =>
  unfinished() ? "unfinished drawing" : label("undo");
export const redoLabel = (): string | undefined =>
  unfinished() ? undefined : label("redo");

function run(dir: Direction): void {
  for (const d of domains.values()) d.flush?.();
  const open = unfinished();
  if (open) {
    if (dir === "undo") open.drop?.();
    return;
  }
  const r = history.run(
    dir,
    shown,
    (step, changes) => domains.get(step.domain)?.apply(step, changes) ?? [],
  );
  bump();
  if (r.dropped && !r.label)
    showNotice(`Nothing to ${dir}: it was changed somewhere else since.`);
}

export const undo = (): void => run("undo");
export const redo = (): void => run("redo");

createRoot(() =>
  createEffect(
    on(
      () => currentUser()?.id,
      () => {
        history.clear();
        bump();
      },
      { defer: true },
    ),
  ),
);
