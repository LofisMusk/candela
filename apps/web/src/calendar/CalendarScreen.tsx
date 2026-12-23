// Phone calendar (More → Calendar): the panel as a full-screen page.
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import "../pine/pine.css";
import CalendarPanel from "./CalendarPanel";

export default function CalendarScreen(props: {
  onClose: () => void;
  onOpen: (symbol: string) => void;
}) {
  return (
    <Portal>
      <div class="pd-scrim full">
        <div
          class="pd-dialog full cal-screen"
          role="dialog"
          aria-modal="true"
          aria-label="Calendar"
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
            <h2>Calendar</h2>
          </div>
          <CalendarPanel touch bare onOpen={props.onOpen} onLeave={props.onClose} />
        </div>
      </div>
    </Portal>
  );
}
