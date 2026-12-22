// Desktop right-click menu of the chart: on a drawing (edit, lock, hide, remove) or on
// anything else in a pane (alert and orders at the price, view, objects). The lists are
// in layout/menus.ts; status lines and the price axis have their own menus.
import type { PaperSide } from "../api/types";
import type { ChartTarget } from "../chart/ChartView";
import { priceScale } from "../chart/priceScale";
import {
  askRemoveAll,
  deselectDrawing,
  drawingById,
  drawingCount,
  drawingPrefs,
  editText,
  patchDrawing,
  removeDrawing,
} from "../drawings/store";
import { toolInfo } from "../drawings/tools";
import { chartMenu, drawingMenu } from "../layout/menus";
import { autoDecimals, formatPrice, splitSymbol } from "../market/format";
import { quotes } from "../market/quotes";
import { chartIndicators } from "../pine/store";
import { addToWatchlist, symbol, volumePref, watchlist } from "../state/workspace";
import ContextMenu from "../ui/ContextMenu";
import { copyText } from "../ui/clipboard";
import type { MenuEntry } from "../ui/menu";
import { lastPrice, openCreateAlert } from "./store";

export default function ChartContextMenu(props: {
  target: Extract<ChartTarget, { on: "pane" | "drawing" }>;
  onTrade: (side: PaperSide) => void;
  onGoToDate: () => void;
  onIndicators: () => void;
  onObjects: () => void;
  onRemoveIndicators: () => void;
  onClose: () => void;
}) {
  const { target } = props;
  const drawing = target.on === "drawing" ? drawingById(target.id) : undefined;

  const drawingEntries = (id: string) =>
    drawingMenu(drawing!, drawingPrefs().locked, {
      editText: () => editText(id),
      patch: (patch) => {
        patchDrawing(id, patch);
        // No style bar for a drawing that can no longer be seen.
        if ("visible" in patch && !patch.visible) deselectDrawing();
      },
      openObjects: () => props.onObjects(),
      remove: () => removeDrawing(id),
    });

  const chartEntries = () => {
    const sym = symbol();
    const at = target.on === "pane" ? target.price : undefined;
    const decimals = quotes[sym]?.decimals ?? autoDecimals(at ?? 0);
    // As shown on the scale, not the pixel's 23127.7735046.
    const price = at === undefined ? undefined : Number(at.toFixed(decimals));
    const alertPrice = price ?? lastPrice();
    const shown = (p?: number) =>
      p === undefined ? undefined : formatPrice(p, decimals);
    return chartMenu(
      {
        ticker: splitSymbol(sym).ticker,
        price: shown(price),
        alertPrice: shown(alertPrice),
        inWatchlist: watchlist().includes(sym),
        indicators: chartIndicators().length + (volumePref() === "removed" ? 0 : 1),
        drawings: drawingCount(),
      },
      {
        addAlert: () => openCreateAlert({ price: alertPrice }),
        trade: (side) => props.onTrade(side),
        // Plain digits, so it pastes into any number field.
        copyPrice: () => void copyText(price!.toFixed(decimals)),
        addToWatchlist: () => addToWatchlist(sym),
        goToDate: () => props.onGoToDate(),
        resetView: () => priceScale.resetView(),
        openIndicators: () => props.onIndicators(),
        openObjects: () => props.onObjects(),
        removeIndicators: () => props.onRemoveIndicators(),
        removeDrawings: () => askRemoveAll(true),
      },
    );
  };

  // Built once: prices keep moving, but the menu must show what it was opened on.
  const entries: MenuEntry[] = drawing ? drawingEntries(drawing.id) : chartEntries();
  return (
    <ContextMenu
      x={target.x}
      y={target.y}
      label={drawing ? "Drawing" : "Chart"}
      title={drawing && toolInfo(drawing.kind)?.label}
      entries={entries}
      onClose={() => props.onClose()}
    />
  );
}
