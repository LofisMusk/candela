import { Show, createSignal, onCleanup } from "solid-js";
import type { LoadStatus } from "./seriesLoad";

/**
 * What the chart says while its bars are late or missing: in the middle of an empty chart,
 * in the corner of one that shows bars.
 */
export default function LoadNote(props: {
  status: LoadStatus;
  /** The provider's display name, if known. */
  source?: string;
  corner: boolean;
  onRetry: () => void;
}) {
  return (
    <Show when={props.status.slow || props.status.problem}>
      <div class="chart-load" classList={{ corner: props.corner }}>
        <Show
          when={props.status.problem}
          fallback={
            <p role="status">Waiting for {props.source ?? "the data provider"}…</p>
          }
        >
          {(problem) => (
            <>
              <div role="status">
                <p class="chart-load-text">{problem().text}</p>
                <Show when={problem().hint}>
                  <p>{problem().hint}</p>
                </Show>
              </div>
              <Show when={props.status.busy || props.status.retryAt}>
                {/* Counts every second: not for screen readers. */}
                <p class="chart-load-next" aria-hidden="true">
                  <Show when={props.status.retryAt} fallback="Trying again…">
                    {(at) => <Countdown to={at()} />}
                  </Show>
                </p>
              </Show>
              <Show when={problem().again}>
                {/* Not `disabled` while busy: that would drop the keyboard focus. */}
                <button
                  type="button"
                  class="pd-btn chart-load-retry"
                  aria-disabled={props.status.busy ? "true" : undefined}
                  onClick={() => props.onRetry()}
                >
                  Try again
                </button>
              </Show>
            </>
          )}
        </Show>
      </div>
    </Show>
  );
}

function Countdown(props: { to: number }) {
  const [now, setNow] = createSignal(Date.now());
  const timer = setInterval(() => setNow(Date.now()), 500);
  onCleanup(() => clearInterval(timer));
  return <>Trying again in {Math.max(1, Math.ceil((props.to - now()) / 1000))} s</>;
}
