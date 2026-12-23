// What to do with a screenshot: the menu under the toolbar's camera button (desktop).
import ContextMenu from "../ui/ContextMenu";
import { menuEntries } from "../ui/menu";
import {
  canCopyImage,
  canShareImage,
  copyScreenshot,
  downloadScreenshot,
  shareScreenshot,
} from "./screenshot";

export default function ScreenshotMenu(props: {
  anchor: HTMLElement;
  onClose: () => void;
}) {
  const at = props.anchor.getBoundingClientRect();
  return (
    <ContextMenu
      x={at.left}
      y={at.bottom + 4}
      anchor={props.anchor}
      label="Screenshot"
      entries={menuEntries([
        {
          label: "Download image",
          icon: "download",
          keys: "Alt+S",
          run: () => void downloadScreenshot(),
        },
        {
          label: canCopyImage() ? "Copy image" : "Copy image (needs HTTPS)",
          icon: "copy",
          disabled: !canCopyImage(),
          run: () => void copyScreenshot(),
        },
        canShareImage() && {
          label: "Share image…",
          icon: "share",
          run: () => void shareScreenshot(),
        },
      ])}
      onClose={() => props.onClose()}
    />
  );
}
