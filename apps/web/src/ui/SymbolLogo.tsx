import { Show, createEffect, createSignal, on, onCleanup } from "solid-js";
import { api } from "../api";
import { splitSymbol } from "../market/format";
import { LogoLoader } from "./logoLoader";
import "./symbol-logo.css";

const IMAGE_TYPES = ["image/png", "image/jpeg"];

/**
 * From the user's own server, with the access token (`<img src>` cannot send
 * it). A data URL, so nothing has to be revoked when it is dropped.
 */
async function loadLogo(symbol: string, freeOnly: boolean): Promise<string | undefined> {
  const params = new URLSearchParams({ symbol });
  if (freeOnly) params.set("free_only", "true");
  const blob = await api.blob(`/api/v1/logos?${params}`);
  if (blob.size === 0 || !IMAGE_TYPES.includes(blob.type)) return undefined; // 204
  const url = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(new Error("unreadable image"));
    reader.readAsDataURL(blob);
  });
  // Decoded before it is shown: a broken image never replaces the letter.
  const image = new Image();
  image.src = url;
  await image.decode();
  return url;
}

const logos = new LogoLoader(loadLogo);
api.onSession((user) => {
  if (!user) logos.clear();
});

/** One observer for all logos: rows that are never scrolled to cost nothing. */
const onVisible = new WeakMap<Element, (visible: boolean) => void>();
let observer: IntersectionObserver | undefined;
function observe(el: Element, callback: (visible: boolean) => void): () => void {
  observer ??= new IntersectionObserver(
    (entries) => {
      for (const e of entries) onVisible.get(e.target)?.(e.isIntersecting);
    },
    { rootMargin: "200px" },
  );
  onVisible.set(el, callback);
  observer.observe(el);
  return () => {
    observer?.unobserve(el);
    onVisible.delete(el);
  };
}

/**
 * The logo of a symbol's coin or company in a round badge; its first letter
 * until the logo is there, and whenever there is none. `class` gives the size.
 */
export default function SymbolLogo(props: {
  symbol: string;
  class: string;
  /** The user has not picked this symbol: do not spend the server's logo credits. */
  freeOnly?: boolean;
}) {
  let el!: HTMLSpanElement;
  const [src, setSrc] = createSignal(logos.peek(props.symbol));
  createEffect(
    on([() => props.symbol, () => props.freeOnly ?? false], ([symbol, freeOnly]) => {
      setSrc(logos.peek(symbol));
      if (src() !== undefined) return;
      let stop: (() => void) | undefined;
      const unobserve = observe(el, (visible) => {
        stop?.();
        stop = visible ? logos.watch(symbol, freeOnly, setSrc) : undefined;
      });
      onCleanup(() => {
        unobserve();
        stop?.();
      });
    }),
  );
  return (
    <span
      ref={el}
      class={`symbol-logo ${props.class}`}
      classList={{ loaded: src() !== undefined }}
      aria-hidden="true"
    >
      <Show when={src()} fallback={splitSymbol(props.symbol).ticker.slice(0, 1)}>
        {(url) => <img src={url()} alt="" draggable={false} />}
      </Show>
    </span>
  );
}
