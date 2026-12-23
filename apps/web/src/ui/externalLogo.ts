// Logos the browser loads from Elbstream itself, because their free plan allows no
// proxy and no cache of ours (docs/data-providers.md#logos). Which picture belongs to
// a symbol is decided by the server. No DOM and no network here, so it can be tested.
import { splitSymbol } from "../market/format";

export const ELBSTREAM = {
  /** The link their terms ask for, with their wording. */
  href: "https://elbstream.com/logos",
  text: "Logos by Elbstream",
  images: "https://api.elbstream.com/",
} as const;

/** Whether `url`, as the logo loader gives it, is a picture at Elbstream. */
export const isExternal = (url: string): boolean => url.startsWith(ELBSTREAM.images);

/** The address in the server's JSON answer; undefined when this app must not load it. */
export function externalLogo(answer: unknown): string | undefined {
  const { url, source } = (answer ?? {}) as { url?: unknown; source?: unknown };
  return source === "elbstream" && typeof url === "string" && isExternal(url)
    ? url
    : undefined;
}

/** Providers whose US tickers do not say where they are listed. */
const BARE_TICKERS = new Set(["YAHOO", "ALPACA", "DATABENTO"]);

/**
 * The query of `GET /logos` for a symbol. The exchange goes along where a bare US
 * ticker needs it: `SAN` is Santander in New York and Sanofi in Paris.
 */
export function logoQuery(symbol: string, exchange?: string): string {
  const query = new URLSearchParams({ symbol });
  const { provider, ticker } = splitSymbol(symbol);
  if (
    exchange &&
    BARE_TICKERS.has(provider) &&
    /^[A-Z]{1,5}([.-][A-Z]{1,2})?$/.test(ticker)
  )
    query.set("exchange", exchange);
  return query.toString();
}

/**
 * Which addresses have a picture. Each is loaded once before it shows, so a broken
 * image never replaces a letter; one without a picture is left alone for a while.
 */
export class ImageCheck {
  private readonly good = new Set<string>();
  private readonly bad = new Map<string, number>();
  private readonly loading = new Map<string, Promise<boolean>>();

  constructor(
    private readonly load: (url: string) => Promise<unknown>,
    private readonly retryMs = 3_600_000,
  ) {}

  ready(url: string): boolean {
    return this.good.has(url);
  }

  check(url: string): Promise<boolean> {
    if (this.good.has(url)) return Promise.resolve(true);
    const failed = this.bad.get(url);
    if (failed !== undefined && Date.now() - failed < this.retryMs)
      return Promise.resolve(false);
    let result = this.loading.get(url);
    if (!result) {
      result = this.load(url).then(
        () => (this.good.add(url), true),
        () => (this.bad.set(url, Date.now()), false),
      );
      this.loading.set(url, result);
      void result.then(() => this.loading.delete(url));
    }
    return result;
  }
}
