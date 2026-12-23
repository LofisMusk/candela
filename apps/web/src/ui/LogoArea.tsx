import {
  Show,
  createContext,
  createSignal,
  useContext,
  type Accessor,
  type JSX,
} from "solid-js";
import { ELBSTREAM } from "./externalLogo";

const Area = createContext<{ used: Accessor<boolean>; use: () => void }>();

/**
 * A part of the page that credits Elbstream. Only a `SymbolLogo` inside one may show
 * their logos; put a `LogoCredit` where it is in view together with them.
 */
export function LogoArea(props: { children: JSX.Element }) {
  // Stays on once it is, so the link does not come and go while a list changes.
  const [used, setUsed] = createSignal(false);
  return (
    <Area.Provider value={{ used, use: () => setUsed(true) }}>
      {props.children}
    </Area.Provider>
  );
}

export const useLogoArea = () => useContext(Area);

/**
 * The link Elbstream's free plan asks for, from the first of their logos on. At least
 * 12 pt (16 px), and never hidden, cut or folded away: that is the condition.
 */
export function LogoCredit() {
  const area = useLogoArea();
  return (
    <Show when={area?.used()}>
      <div class="logo-credit">
        <a href={ELBSTREAM.href} target="_blank" rel="noopener">
          {ELBSTREAM.text}
        </a>
      </div>
    </Show>
  );
}
