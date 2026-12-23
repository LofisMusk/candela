// A full-screen page over the phone layout, with a back button (More → …).
import type { JSX } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "./Icon";
import "../pine/pine.css";

export default function Screen(props: {
  title: string;
  onClose: () => void;
  children: JSX.Element;
}) {
  return (
    <Portal>
      <div class="pd-scrim full">
        <div
          class="pd-dialog full"
          role="dialog"
          aria-modal="true"
          aria-label={props.title}
        >
          <div class="pd-head">
            <button
              type="button"
              class="pd-icon md-back"
              aria-label="Back"
              onClick={() => props.onClose()}
            >
              <Icon name="back" size={22} />
            </button>
            <h2>{props.title}</h2>
          </div>
          {props.children}
        </div>
      </div>
    </Portal>
  );
}
