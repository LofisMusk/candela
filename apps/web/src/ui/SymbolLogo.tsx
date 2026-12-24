import {
  Match,
  Switch,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  untrack,
} from "solid-js";
import { api } from "../api";
import { splitSymbol } from "../market/format";
import { quotes } from "../market/quotes";
import { ImageCheck, externalLogo, isExternal, logoQuery } from "./externalLogo";
import { useLogoArea } from "./LogoArea";
import { LogoLoader } from "./logoLoader";
import { BADGE_BOX, badgeMarkup, marketBadge } from "./marketBadge";
import "./symbol-logo.css";

const IMAGE_TYPES = ["image/png", "image/jpeg"];

/**
 * From the user's own server, with the access token (`<img src>` cannot send
 * it). A data URL, so nothing has to be revoked when it is dropped; or the
 * address of a picture at Elbstream, which is not loaded yet.
 */
async function loadLogo(query: string, freeOnly: boolean): Promise<string | undefined> {
  const blob = await api.blob(
    `/api/v1/logos?${query}${freeOnly ? "&free_only=true" : ""}`,
  );
  if (blob.type === "application/json")
    return externalLogo(JSON.parse(await blob.text()));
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

/** Only the browser's own cache keeps these pictures. */
const external = new ImageCheck((url) => {
  const image = new Image();
  image.referrerPolicy = "no-referrer";
  image.src = url;
  return image.decode();
});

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
 * until the logo is there, and whenever there is none. Index and rate markets have
 * a badge of ours instead, at once (`marketBadge.ts`). `class` gives the size.
 *
 * Logos from Elbstream show only inside a `LogoArea`, which credits them.
 */
export default function SymbolLogo(props: {
  symbol: string;
  /** Where it is listed, if the quotes do not know the symbol. */
  exchange?: string;
  class: string;
  /** The user has not picked this symbol: do not spend the server's logo credits. */
  freeOnly?: boolean;
}) {
  let el!: HTMLSpanElement;
  const area = useLogoArea();
  const badge = createMemo(() => marketBadge(props.symbol));
  const query = createMemo(() =>
    logoQuery(props.symbol, props.exchange ?? quotes[props.symbol]?.exchange),
  );
  const loaded = () => {
    const url = logos.peek(query());
    return url && (!isExternal(url) || (area && external.ready(url))) ? url : undefined;
  };
  const [src, setSrc] = createSignal(untrack(loaded));
  const show = (url: string) => {
    if (isExternal(url)) area?.use();
    setSrc(url);
  };
  createEffect(
    on(
      [() => props.symbol, query, () => props.freeOnly ?? false],
      ([symbol, query, freeOnly], before) => {
        // Drawn here: nothing to ask for.
        if (badge()) return void setSrc(undefined);
        const url = loaded();
        if (url) show(url);
        // The same symbol, only its exchange became known: a logo stays.
        else if (symbol !== before?.[0]) setSrc(undefined);
        if (src() !== undefined) return;
        let current = true;
        let stop: (() => void) | undefined;
        const found = async (url: string) => {
          if (isExternal(url) && !(area && (await external.check(url)))) return;
          if (current) show(url);
        };
        const unobserve = observe(el, (visible) => {
          stop?.();
          stop = visible
            ? logos.watch(query, freeOnly, (url) => void found(url))
            : undefined;
        });
        onCleanup(() => {
          current = false;
          unobserve();
          stop?.();
        });
      },
    ),
  );
  return (
    <span
      ref={el}
      class={`symbol-logo ${props.class}`}
      classList={{ loaded: !badge() && src() !== undefined, drawn: !!badge() }}
      style={{ background: badge()?.color }}
      aria-hidden="true"
    >
      <Switch fallback={splitSymbol(props.symbol).ticker.slice(0, 1)}>
        <Match when={badge()}>
          {(drawn) => (
            <svg
              viewBox={`0 0 ${BADGE_BOX} ${BADGE_BOX}`}
              // Built from the constants in marketBadge.ts, never from user input.
              innerHTML={badgeMarkup(drawn().text)}
            />
          )}
        </Match>
        <Match when={src()}>
          {(url) => (
            <img
              src={url()}
              alt=""
              draggable={false}
              referrerpolicy="no-referrer"
              onError={() => setSrc(undefined)}
            />
          )}
        </Match>
      </Switch>
    </span>
  );
}
