// A short message over the chart that goes away by itself ("Image copied.").
import { createSignal } from "solid-js";

const NOTICE_MS = 6000;

const [notice, setNotice] = createSignal<string>();
let timer: ReturnType<typeof setTimeout> | undefined;

export { notice };

export function showNotice(text: string) {
  setNotice(text);
  clearTimeout(timer);
  timer = setTimeout(() => setNotice(undefined), NOTICE_MS);
}
