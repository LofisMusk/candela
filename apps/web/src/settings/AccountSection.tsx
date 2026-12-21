import { useNavigate } from "@solidjs/router";
import { createResource, Show } from "solid-js";
import { api } from "../api";
import { currentServerLabel, SERVER_PICKER } from "../api/server";
import { currentUser } from "../auth/session";
import { signOut } from "../auth/signOut";
import { databentoSpend, formatDate } from "./model";

/** Month-to-date Databento spend; only `CANDELA_ADMINS` may read it (others get 403: no row). */
const loadDatabentoUsage = () =>
  api.get("/api/v1/admin/databento").catch(() => undefined);

export default function AccountSection(props: { touch: boolean }) {
  const navigate = useNavigate();
  const [databento] = createResource(loadDatabentoUsage);
  const onSignOut = () => {
    navigate("/", { replace: true });
    void signOut();
  };
  return (
    <>
      <div class="st-group">
        <div class="st-row">
          <span>Username</span>
          <span class="st-value">{currentUser()?.username}</span>
        </div>
        <div class="st-row">
          <span>Email</span>
          <span class="st-value">
            {currentUser()?.email}
            <Show when={currentUser() && !currentUser()!.email_verified}>
              <span class="muted"> · not verified</span>
            </Show>
          </span>
        </div>
        <Show when={SERVER_PICKER}>
          <div class="st-row">
            <span>Server</span>
            <span class="st-value" title="Change it on the sign-in screen">
              {currentServerLabel()}
            </span>
          </div>
        </Show>
        <Show when={currentUser()}>
          {(u) => (
            <div class="st-row">
              <span>Member since</span>
              <span class="st-value">{formatDate(u().created_at)}</span>
            </div>
          )}
        </Show>
        <Show when={databento()}>
          {(u) => (
            <div class="st-row">
              <span>Databento this month</span>
              <span class="st-value" title="Server-wide history purchases (admins only)">
                {databentoSpend(u())}
              </span>
            </div>
          )}
        </Show>
      </div>
      <div class="st-group" classList={{ "st-actions": !props.touch }}>
        <button
          type="button"
          class={props.touch ? "st-row st-danger" : "pd-btn"}
          onClick={onSignOut}
        >
          Sign out
        </button>
      </div>
    </>
  );
}
