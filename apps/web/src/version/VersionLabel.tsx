// The running version as a short commit hash linking to GitHub: `1a2b3c4`, or
// `web 1a2b3c4 · server 5d6e7f8` when the two differ. `dev` in local builds.
import { createEffect, For, Show } from "solid-js";
import {
  commitUrl,
  shortCommit,
  versionParts,
  WEB_COMMIT,
  type VersionPart,
} from "./commit";
import { askServerCommit, serverCommit } from "./serverCommit";
import "./version.css";

const NAMES = { web: "Web app version", server: "Server version" };

function Hash(props: { part: VersionPart }) {
  const name = () => (props.part.of ? NAMES[props.part.of] : "Version");
  const short = () => shortCommit(props.part.commit);
  return (
    <Show
      when={props.part.commit}
      fallback={<span title={`${name()}: local build, commit unknown`}>{short()}</span>}
    >
      {(commit) => (
        <a
          href={commitUrl(commit())}
          target="_blank"
          rel="noopener"
          aria-label={`${name()} ${short()}, open the commit on GitHub`}
          title={`${name()} ${short()}: open the commit on GitHub`}
        >
          {short()}
        </a>
      )}
    </Show>
  );
}

export default function VersionLabel() {
  createEffect(() => void askServerCommit());
  return (
    <span class="version">
      <For each={versionParts(WEB_COMMIT, serverCommit())}>
        {(part, i) => (
          <>
            {i() > 0 ? " · " : ""}
            {part.of ? `${part.of} ` : ""}
            <Hash part={part} />
          </>
        )}
      </For>
    </span>
  );
}
