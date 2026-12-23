// Asked once when a browser that has a layout of its own signs in to an account that has
// another one. Provisional: goes away once layouts can be picked from a list.
import { For, Show } from "solid-js";
import { chartTypeInfo } from "../chart/look";
import { splitSymbol, timeframeLabel } from "../market/format";
import type { LayoutContent } from "../state/layoutDoc";
import { layoutChoice } from "../state/workspaceSync";
import Modal from "../ui/Modal";
import { useIsMobile } from "./useIsMobile";
import "./layout-choice.css";

function describe(layout: LayoutContent): string[] {
  return layout.charts
    .filter((c) => layout.shown.includes(c.id))
    .map((c) => {
      const n = c.indicators.length;
      return [
        splitSymbol(c.symbol).ticker,
        timeframeLabel(c.timeframe),
        chartTypeInfo(c.look.type).label,
        n ? `${n} ${n === 1 ? "indicator" : "indicators"}` : "",
      ]
        .filter(Boolean)
        .join(", ");
    });
}

export default function LayoutChoice() {
  const isMobile = useIsMobile();
  return (
    <Show when={layoutChoice()} keyed>
      {(c) => (
        <Modal
          title="Which charts do you want to keep?"
          mode={isMobile() ? "sheet" : "dialog"}
          width={460}
          onClose={() => c.choose("account")}
          footer={
            <>
              <button type="button" class="pd-btn" onClick={() => c.choose("browser")}>
                Use this browser's
              </button>
              <button
                type="button"
                class="pd-btn primary"
                onClick={() => c.choose("account")}
              >
                Use the account's
              </button>
            </>
          }
        >
          <div class="md-text">
            Charts are now the same on all your devices. The ones you do not pick stay
            saved in your account.
          </div>
          <div class="lc-sides">
            <For
              each={[
                { title: "In your account", lines: describe(c.account) },
                { title: "In this browser", lines: describe(c.browser) },
              ]}
            >
              {(side) => (
                <section>
                  <h3>{side.title}</h3>
                  <ul>
                    <For each={side.lines}>{(line) => <li>{line}</li>}</For>
                  </ul>
                </section>
              )}
            </For>
          </div>
        </Modal>
      )}
    </Show>
  );
}
