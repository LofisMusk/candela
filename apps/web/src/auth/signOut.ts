import { auth } from "../api";
import { forgetPushOnSignOut } from "../notifications/push";

/** Signs out, first stopping Web Push to this device for this account. */
export async function signOut(): Promise<void> {
  await forgetPushOnSignOut();
  await auth.logout();
}
