// "Compare or add symbol": the compared symbols with their colour and scale. With none on
// the chart it opens the search at once.
import { For, Show, createSignal } from "solid-js";
import { splitSymbol, symbolSource } from "../market/format";
import { chartLook } from "../state/workspace";
import Icon from "../ui/Icon";
import Modal from "../ui/Modal";
import { LogoArea, LogoCredit } from "../ui/LogoArea";
import SymbolLogo from "../ui/SymbolLogo";
import SymbolSearch from "../ui/SymbolSearch";
import { COMPARE_SCALES, MAX_COMPARED, type CompareScale } from "./compare";
import { addCompared, compared, patchCompared, removeCompared } from "./compareStore";
import { chartTypeInfo, hasTimeAxis } from "./look";
import "./chart.css";

export default function CompareDialog(props: { sheet?: boolean; onClose: () => void }) {
  const [adding, setAdding] = createSignal(compared().length === 0);
  /** A new symbol is drawn like the last one. */
  const newScale = () => compared().at(-1)?.scale ?? "percent";
  const stopAdding = () => {
    setAdding(false);
    if (!compared().length) props.onClose();
  };
  return (
    <Show
      when={!adding()}
      fallback={
        <SymbolSearch
          label="Compare with"
          fullscreen={props.sheet}
          onPick={(symbol) => {
            addCompared(symbol, newScale());
            stopAdding();
          }}
          onClose={stopAdding}
        />
      }
    >
      <Modal
        title="Compare symbols"
        mode={props.sheet ? "sheet" : "dialog"}
        width={480}
        clear
        class="cs-dialog"
        onClose={props.onClose}
        footer={
          <>
            <button
              type="button"
              class="pd-btn"
              disabled={compared().length >= MAX_COMPARED}
              onClick={() => setAdding(true)}
            >
              Add symbol…
            </button>
            <button type="button" class="pd-btn primary" onClick={() => props.onClose()}>
              Done
            </button>
          </>
        }
      >
        <div class="fm">
          <LogoArea>
            <For
              each={compared().map((i) => i.symbol)}
              fallback={<p class="muted">No symbols are compared.</p>}
            >
              {(symbol) => {
                const item = () => compared().find((i) => i.symbol === symbol);
                const { ticker } = splitSymbol(symbol);
                return (
                  <div class="cp-row" classList={{ off: !item()?.visible }}>
                    <input
                      type="color"
                      class="cs-swatch"
                      aria-label={`Colour of ${ticker}`}
                      value={item()?.color}
                      onInput={(e) =>
                        patchCompared(symbol, { color: e.currentTarget.value })
                      }
                    />
                    <SymbolLogo symbol={symbol} class="wl-badge" />
                    <span class="cp-name" title={symbol}>
                      {ticker}
                      <Show when={symbolSource(symbol)}>
                        {(source) => <small class="muted"> {source()}</small>}
                      </Show>
                    </span>
                    <select
                      aria-label={`Scale of ${ticker}`}
                      value={item()?.scale}
                      onChange={(e) =>
                        patchCompared(symbol, {
                          scale: e.currentTarget.value as CompareScale,
                        })
                      }
                    >
                      <For each={COMPARE_SCALES}>
                        {(s) => <option value={s.id}>{s.label}</option>}
                      </For>
                    </select>
                    <button
                      type="button"
                      class="pd-icon"
                      aria-label={`${item()?.visible ? "Hide" : "Show"} ${ticker}`}
                      title={item()?.visible ? "Hide" : "Show"}
                      onClick={() => patchCompared(symbol, { visible: !item()?.visible })}
                    >
                      <Icon name={item()?.visible ? "eye" : "eye-off"} />
                    </button>
                    <button
                      type="button"
                      class="pd-icon"
                      aria-label={`Remove ${ticker}`}
                      title="Remove"
                      onClick={() => removeCompared(symbol)}
                    >
                      <Icon name="trash" />
                    </button>
                  </div>
                );
              }}
            </For>
            <LogoCredit />
          </LogoArea>
          <p class="cp-hint">
            Percent shows the change since the first bar on screen, so all lines start at
            the same point.
          </p>
          <Show when={!hasTimeAxis(chartLook().type)}>
            <p class="cp-hint">
              {chartTypeInfo(chartLook().type).label} bars do not follow time: a line
              shows the symbol's price at the moment each of them was finished.
            </p>
          </Show>
        </div>
      </Modal>
    </Show>
  );
}
