// The account the user can trade with now: the paper account, or the practice account of
// a bar replay. Never both, so they cannot be mistaken for each other.
import { Show, type JSX } from "solid-js";
import { ReplayGuard } from "../chart/ReplayBar";
import { currentDesk, type TradingDesk } from "./desk";

/** While the start of a replay is being picked. */
export const PickStart = () => (
  <ReplayGuard text="Pick the bar to start from. Orders then go to a practice account, not to your paper accounts." />
);

export default function DeskView(props: {
  children: (desk: TradingDesk) => JSX.Element;
}) {
  return (
    <Show when={currentDesk()} keyed fallback={<PickStart />}>
      {props.children}
    </Show>
  );
}
