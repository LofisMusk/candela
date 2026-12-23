// Help: the keyboard shortcuts (from the table the app itself uses, shortcuts/keymap.ts),
// touch gestures on phones, and the guides in the repository. Right panel on desktop, a
// page under More on phones.
import { For, Show } from "solid-js";
import { helpGroups } from "../shortcuts/keymap";
import "./help.css";

const DOCS = "https://github.com/LofisMusk/candela/blob/main/docs";
const GUIDES = [
  { label: "Pine Script: what is supported", file: "pine.md" },
  { label: "Pine Script: list of functions", file: "pine-coverage.md" },
  { label: "Market data and API keys", file: "data-providers.md" },
  { label: "Running your own server", file: "self-hosting.md" },
];

const GESTURES = [
  { label: "Move the chart", keys: ["Drag"] },
  { label: "Zoom", keys: ["Pinch"] },
  { label: "Crosshair", keys: ["Hold, then drag"] },
  { label: "Hide the crosshair", keys: ["Tap"] },
  { label: "Fit prices again", keys: ["Double-tap the price scale"] },
  { label: "Indicator menu", keys: ["Tap its name on the chart"] },
  { label: "Select a drawing", keys: ["Tap it"] },
];

function Rows(props: { rows: { label: string; keys: string[] }[] }) {
  return (
    <dl class="hp-rows">
      <For each={props.rows}>
        {(row) => (
          <div>
            <dt>{row.label}</dt>
            <dd>
              <For each={row.keys}>{(k) => <kbd>{k}</kbd>}</For>
            </dd>
          </div>
        )}
      </For>
    </dl>
  );
}

export default function HelpPanel(props: { touch?: boolean }) {
  return (
    <div class="hp" classList={{ touch: props.touch }}>
      <section>
        <h3>Guides</h3>
        <ul class="hp-links">
          <For each={GUIDES}>
            {(g) => (
              <li>
                <a href={`${DOCS}/${g.file}`} target="_blank" rel="noopener">
                  {g.label}
                </a>
              </li>
            )}
          </For>
        </ul>
      </section>
      <Show when={props.touch}>
        <section>
          <h3>Touch</h3>
          <Rows rows={GESTURES} />
        </section>
        <p class="hp-note">Keyboard shortcuts work in the desktop layout.</p>
      </Show>
      <For each={helpGroups()}>
        {(g) => (
          <section>
            <h3>{g.title}</h3>
            <Show when={g.note}>
              <p class="hp-note">{g.note}</p>
            </Show>
            <Rows rows={g.rows} />
          </section>
        )}
      </For>
    </div>
  );
}
