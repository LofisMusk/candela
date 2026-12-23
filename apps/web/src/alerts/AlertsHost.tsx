// Rendered once by LayoutSwitch for both shells: the create/edit dialog (a
// full-screen sheet on phones) and the toasts for alerts that fire while the
// app is open.
import { For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import AlertDialog from "./AlertDialog";
import {
  alertDialog,
  alertToasts,
  closeAlertDialog,
  dismissToast,
  showAlert,
} from "./store";
import "./alerts.css";

export default function AlertsHost(props: { sheet?: boolean }) {
  return (
    <>
      <Show when={alertDialog()} keyed>
        {(req) => (
          <AlertDialog
            alert={req.kind === "edit" ? req.alert : undefined}
            seed={req.kind === "create" ? req.seed : undefined}
            sheet={props.sheet}
            onClose={closeAlertDialog}
          />
        )}
      </Show>
      <Portal>
        <div class="al-toasts" classList={{ sheet: props.sheet }} aria-live="assertive">
          <For each={alertToasts()}>
            {(t) => (
              <div class="al-toast" role="alert">
                <Icon name="bell" />
                <button
                  type="button"
                  class="al-toast-body"
                  title="Show the chart and the alert"
                  onClick={() => {
                    showAlert({ ...t, id: t.alertId });
                    dismissToast(t.key);
                  }}
                >
                  <b>{t.title}</b>
                  <span>{t.body}</span>
                </button>
                <button
                  type="button"
                  class="al-icon"
                  aria-label="Dismiss"
                  onClick={() => dismissToast(t.key)}
                >
                  <Icon name="close" />
                </button>
              </div>
            )}
          </For>
        </div>
      </Portal>
    </>
  );
}
