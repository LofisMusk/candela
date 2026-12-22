// Pieces the three import previews share.
import { For, Show, type JSX } from "solid-js";
import type { SkippedLine } from "./api";

export const plural = (n: number, one: string, many = `${one}s`) =>
  `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

/** One file (or batch) with a heading. */
export function Part(props: { title: string; file: string; children: JSX.Element }) {
  return (
    <section class="st-section im-part" aria-label={`${props.title}: ${props.file}`}>
      <h3>{props.title}</h3>
      <p class="im-file">{props.file}</p>
      {props.children}
    </section>
  );
}

/** Label left, value right. */
export function Fact(props: { label: string; children: JSX.Element }) {
  return (
    <div class="st-row">
      <span>{props.label}</span>
      <span class="st-value">{props.children}</span>
    </div>
  );
}

/** Lines that are left out, each with its reason. File text is shown as text. */
export function Skipped(props: {
  lines: readonly SkippedLine[];
  total: number;
  title: string;
}) {
  return (
    <Show when={props.total > 0}>
      <details class="im-details" open={props.total <= 10}>
        <summary>
          {props.title} ({props.total.toLocaleString("en-US")})
        </summary>
        <table class="im-table">
          <thead>
            <tr>
              <th class="n">Line</th>
              <th>Entry</th>
              <th>Reason</th>
            </tr>
          </thead>
          <tbody>
            <For each={props.lines}>
              {(l) => (
                <tr>
                  <td class="n">{l.line}</td>
                  <td class="im-wrap">{l.text || "—"}</td>
                  <td>{l.reason}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
        <Show when={props.total > props.lines.length}>
          <p class="muted">
            and {(props.total - props.lines.length).toLocaleString("en-US")} more
          </p>
        </Show>
      </details>
    </Show>
  );
}
