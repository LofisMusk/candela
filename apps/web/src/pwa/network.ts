// Online/offline as a signal. `navigator.onLine === false` is reliable (no
// network at all); `true` only means "maybe", so callers still handle failures.
import { createSignal } from "solid-js";

const [online, setOnline] = createSignal(navigator.onLine);
window.addEventListener("online", () => setOnline(true));
window.addEventListener("offline", () => setOnline(false));

export { online };
