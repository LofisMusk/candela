// Right panel: everything on the chart (volume, indicators, drawings) with hide and remove.
import { For, Show, type JSX } from "solid-js";
import {
  drawingList,
  patchDrawing,
  removeDrawing,
  selectDrawing,
  selectedDrawing,
} from "../drawings/store";
import { toolInfo } from "../drawings/tools";
import {
  VOLUME_UID,
  chartIndicators,
  indicatorTitle,
  removeChartIndicator,
  setChartIndicatorVisible,
} from "../pine/store";
import { volumePref } from "../state/workspace";
import { splitSymbol } from "../market/format";
import Icon from "../ui/Icon";
import { compared, patchCompared, removeCompared } from "./compareStore";
import "./chart.css";

function Row(props: {
  name: JSX.Element;
  label: string;
  visible: boolean;
  selected?: boolean;
  onOpen?: () => void;
  onVisible: (visible: boolean) => void;
  onRemove: () => void;
}) {
  return (
    <div class="ob-row" classList={{ off: !props.visible, selected: props.selected }}>
      <button type="button" class="ob-name" onClick={() => props.onOpen?.()}>
        {props.name}
      </button>
      <button
        type="button"
        class="ds-btn small"
        aria-label={`${props.visible ? "Hide" : "Show"} ${props.label}`}
        title={props.visible ? "Hide" : "Show"}
        onClick={() => props.onVisible(!props.visible)}
      >
        <Icon name={props.visible ? "eye" : "eye-off"} size={16} />
      </button>
      <button
        type="button"
        class="ds-btn small"
        aria-label={`Remove ${props.label}`}
        title="Remove"
        onClick={() => props.onRemove()}
      >
        <Icon name="trash" size={16} />
      </button>
    </div>
  );
}

export default function ObjectList(props: {
  onSettings: (uid: string) => void;
  onCompare: () => void;
}) {
  return (
    <>
      <Show when={compared().length}>
        <div class="ob-head">Compared symbols</div>
        <For each={compared()}>
          {(item) => {
            const { ticker } = splitSymbol(item.symbol);
            return (
              <Row
                name={
                  <>
                    <i class="cp-dot" style={{ background: item.color }} />
                    <span>{ticker}</span>
                  </>
                }
                label={ticker}
                visible={item.visible}
                onOpen={() => props.onCompare()}
                onVisible={(visible) => patchCompared(item.symbol, { visible })}
                onRemove={() => removeCompared(item.symbol)}
              />
            );
          }}
        </For>
      </Show>
      <div class="ob-head">Indicators</div>
      <Show when={volumePref() !== "removed"}>
        <Row
          name={<span>Volume</span>}
          label="Volume"
          visible={volumePref() === "shown"}
          onVisible={(v) => setChartIndicatorVisible(VOLUME_UID, v)}
          onRemove={() => removeChartIndicator(VOLUME_UID)}
        />
      </Show>
      <For each={chartIndicators()}>
        {(ind) => (
          <Row
            name={<span>{indicatorTitle(ind)}</span>}
            label={indicatorTitle(ind)}
            visible={ind.visible}
            onOpen={() => props.onSettings(ind.uid)}
            onVisible={(v) => setChartIndicatorVisible(ind.uid, v)}
            onRemove={() => removeChartIndicator(ind.uid)}
          />
        )}
      </For>
      <div class="ob-head">Drawings</div>
      <For
        each={drawingList()}
        fallback={<div class="ob-row muted">No drawings on this symbol.</div>}
      >
        {(d) => {
          const info = toolInfo(d.kind);
          const label = (d.kind === "text" && d.style.text) || info?.label || d.kind;
          return (
            <Row
              name={
                <>
                  <Icon name={info?.icon ?? "pencil"} size={16} />
                  <span>{label}</span>
                </>
              }
              label={label}
              visible={d.visible}
              selected={selectedDrawing()?.id === d.id}
              onOpen={() => selectDrawing(d.id)}
              onVisible={(v) => patchDrawing(d.id, { visible: v })}
              onRemove={() => removeDrawing(d.id)}
            />
          );
        }}
      </For>
    </>
  );
}
