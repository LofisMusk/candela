// The undo and redo stacks. One history for everything on the chart, in the order it
// happened; what a step does is up to its domain (store.ts). Pure and tested.
import { compose, invert, type Change } from "./changes";

export interface Step {
  /** Who applies it: "drawings", "indicators", … */
  domain: string;
  /** Drawings: the symbol they belong to. */
  scope?: string;
  /** What the user did: "move Trend line". */
  label: string;
  changes: Change[];
  /** A step right after one with the same key continues it. */
  key?: string;
}

export const MAX_STEPS = 100;

export interface Outcome {
  /** The step that was undone or redone; none when nothing could be. */
  label?: string;
  /** Steps dropped because everything they did has been changed elsewhere since. */
  dropped: number;
}

export type Direction = "undo" | "redo";
/** Makes changes and returns what really happened. */
export type Apply = (step: Step, changes: Change[]) => Change[];
/** Whether a step concerns what is on the chart now (its symbol is shown). */
export type Shown = (step: Step) => boolean;

function lastIndex(steps: readonly Step[], shown: Shown): number {
  let i = steps.length - 1;
  while (i >= 0 && !shown(steps[i]!)) i--;
  return i;
}

export class History {
  private done: Step[] = [];
  private undone: Step[] = [];

  constructor(private readonly max = MAX_STEPS) {}

  /**
   * Adds what the user just did. That ends the redo of what is on the chart; the
   * drawings of other symbols are not affected and keep theirs.
   */
  record(step: Step, shown: Shown): void {
    if (!step.changes.length) return;
    this.undone = this.undone.filter((s) => !shown(s));
    const last = this.done[this.done.length - 1];
    if (last && step.key !== undefined && last.key === step.key) {
      this.done.pop();
      const changes = compose(last.changes, step.changes);
      if (changes.length) this.done.push({ ...last, changes });
      return;
    }
    this.done.push(step);
    if (this.done.length > this.max) this.done.shift();
  }

  clear(): void {
    this.done = [];
    this.undone = [];
  }

  /** The step `undo` or `redo` would take. */
  next(dir: Direction, shown: Shown): Step | undefined {
    const steps = dir === "undo" ? this.done : this.undone;
    return steps[lastIndex(steps, shown)];
  }

  /**
   * Takes back or repeats the newest step that is shown. A step with nothing left to
   * change is dropped and the one before it is tried.
   */
  run(dir: Direction, shown: Shown, apply: Apply): Outcome {
    const [from, to] =
      dir === "undo" ? [this.done, this.undone] : [this.undone, this.done];
    let dropped = 0;
    for (;;) {
      const i = lastIndex(from, shown);
      if (i < 0) return { dropped };
      const [step] = from.splice(i, 1) as [Step];
      const applied = apply(step, dir === "undo" ? invert(step.changes) : step.changes);
      if (!applied.length) {
        dropped++;
        continue;
      }
      to.push({ ...step, changes: dir === "undo" ? invert(applied) : applied });
      return { label: step.label, dropped };
    }
  }
}
