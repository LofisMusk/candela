// Accounts follow the live market. During a bar replay their numbers would tell what comes
// next, so they are shown only when the user asks.
import { Show, createEffect, createSignal, type JSX } from "solid-js";
import { ReplayGuard } from "../chart/ReplayBar";
import { replay } from "../chart/replay";

export default function LiveAccount(props: { children: JSX.Element }) {
  const [shown, setShown] = createSignal(false);
  createEffect(() => {
    if (!replay.active()) setShown(false);
  });
  return (
    <Show
      when={!replay.active() || shown()}
      fallback={
        <ReplayGuard
          text="Positions and orders follow the live market and show today's prices."
          onShow={() => setShown(true)}
        />
      }
    >
      {props.children}
    </Show>
  );
}
