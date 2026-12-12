// Equity curve of a backtest on a 2D canvas: strategy equity and buy & hold in
// the upper band, drawdown below. Flat lines in the theme's colours.
import { createEffect, onCleanup, onMount } from "solid-js";
import { theme } from "../state/workspace";
import { money } from "./format";
import type { StrategyEquityPoint } from "./types";

export default function EquityChart(props: {
  points: StrategyEquityPoint[];
  currency: string;
}) {
  let canvas!: HTMLCanvasElement;

  const draw = () => {
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (!w || !h) return;
    const dpr = devicePixelRatio || 1;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const css = getComputedStyle(canvas);
    const color = (name: string) => css.getPropertyValue(name).trim() || "#888";
    const pts = props.points;
    if (pts.length < 2) return;

    let lo = Infinity;
    let hi = -Infinity;
    let maxDd = 0;
    for (const p of pts) {
      lo = Math.min(lo, p.equity, p.buyHoldEquity);
      hi = Math.max(hi, p.equity, p.buyHoldEquity);
      maxDd = Math.max(maxDd, p.drawdown);
    }
    if (hi === lo) hi = lo + 1;
    const last = pts.at(-1)!.equity;

    // the axis is as wide as its longest label
    ctx.font = `11px ${css.fontFamily}`;
    const texts = [hi, lo, last, -maxDd].map((v) => money(v, props.currency));
    const axisW = Math.ceil(Math.max(...texts.map((t) => ctx.measureText(t).width))) + 12;
    const plotW = Math.max(10, w - axisW);
    const ddH = Math.round(h * 0.25);
    const eqH = h - ddH - 8;
    const x = (i: number) => (i / (pts.length - 1)) * plotW;

    const pad = (hi - lo) * 0.08;
    lo -= pad;
    hi += pad;
    const y = (v: number) => 4 + (1 - (v - lo) / (hi - lo)) * (eqH - 8);

    // grid: initial capital
    ctx.strokeStyle = color("--c-grid");
    ctx.lineWidth = 1;
    const base = Math.round(y(pts[0]!.equity)) + 0.5;
    ctx.beginPath();
    ctx.moveTo(0, base);
    ctx.lineTo(plotW, base);
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(0, eqH + 4.5);
    ctx.lineTo(plotW, eqH + 4.5);
    ctx.stroke();

    const line = (
      value: (p: StrategyEquityPoint) => number,
      stroke: string,
      width: number,
    ) => {
      ctx.strokeStyle = stroke;
      ctx.lineWidth = width;
      ctx.beginPath();
      pts.forEach((p, i) =>
        i ? ctx.lineTo(x(i), y(value(p))) : ctx.moveTo(x(i), y(value(p))),
      );
      ctx.stroke();
    };
    line((p) => p.buyHoldEquity, color("--c-text-secondary"), 1);
    line((p) => p.equity, color("--c-accent"), 1.5);

    // drawdown, hanging from the separator
    if (maxDd > 0) {
      ctx.fillStyle = color("--c-down");
      ctx.globalAlpha = 0.5;
      const top = eqH + 5;
      const bw = Math.max(1, plotW / pts.length);
      pts.forEach((p, i) => {
        if (p.drawdown > 0)
          ctx.fillRect(x(i) - bw / 2, top, bw, (p.drawdown / maxDd) * (ddH - 6));
      });
      ctx.globalAlpha = 1;
    }

    // right axis: high, low, last equity (high/low give way to the last value)
    ctx.textBaseline = "middle";
    ctx.fillStyle = color("--c-text-secondary");
    const at = (v: number) => Math.min(Math.max(y(v), 8), h - 8);
    const label = (v: number, pos: number) =>
      ctx.fillText(money(v, props.currency), plotW + 8, pos);
    for (const v of [hi - pad, lo + pad])
      if (Math.abs(at(v) - at(last)) >= 14) label(v, at(v));
    ctx.fillStyle = color("--c-accent");
    label(last, at(last));
    if (maxDd > 0) {
      ctx.fillStyle = color("--c-down");
      label(-maxDd, h - 8);
    }
  };

  onMount(() => {
    const ro = new ResizeObserver(draw);
    ro.observe(canvas);
    onCleanup(() => ro.disconnect());
  });
  createEffect(() => {
    void props.points;
    void props.currency;
    void theme();
    // after the theme attribute and styles are applied
    requestAnimationFrame(draw);
  });

  return (
    <canvas
      ref={canvas}
      class="st-equity"
      role="img"
      aria-label="Equity curve with buy and hold and drawdown"
    />
  );
}
