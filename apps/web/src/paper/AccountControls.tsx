// Account switcher plus the account menu (new, edit, deposit, withdraw, reset,
// delete) and the dialogs it opens. Used by the desktop panel and the phone screen.
import { For, Match, Show, Switch, createSignal, onCleanup, onMount } from "solid-js";
import Icon from "../ui/Icon";
import AccountDialog from "./AccountDialog";
import { BalanceDialog, DeleteAccountDialog, ResetDialog } from "./dialogs";
import { paper, selectAccount, selectedAccount } from "./store";
import "./paper.css";

type DialogKind = "new" | "edit" | "deposit" | "withdraw" | "reset" | "delete";

export default function AccountControls(props: { touch?: boolean }) {
  const [menu, setMenu] = createSignal(false);
  const [dialog, setDialog] = createSignal<DialogKind>();
  let wrap!: HTMLDivElement;
  onMount(() => {
    const down = (e: PointerEvent) => {
      if (menu() && !wrap.contains(e.target as Node)) setMenu(false);
    };
    document.addEventListener("pointerdown", down);
    onCleanup(() => document.removeEventListener("pointerdown", down));
  });
  const open = (d: DialogKind) => {
    setMenu(false);
    setDialog(d);
  };
  const items: {
    id: DialogKind;
    label: string;
    needsAccount: boolean;
    danger?: boolean;
  }[] = [
    { id: "new", label: "New account…", needsAccount: false },
    { id: "edit", label: "Edit account…", needsAccount: true },
    { id: "deposit", label: "Deposit…", needsAccount: true },
    { id: "withdraw", label: "Withdraw…", needsAccount: true },
    { id: "reset", label: "Reset account…", needsAccount: true },
    { id: "delete", label: "Delete account…", needsAccount: true, danger: true },
  ];
  return (
    <div class="pa-controls" classList={{ touch: props.touch }} ref={wrap}>
      <Show
        when={paper.accounts.length}
        fallback={
          <button type="button" class="pa-new" onClick={() => setDialog("new")}>
            <Icon name="plus" size={16} /> New paper account
          </button>
        }
      >
        <select
          class="pa-select"
          aria-label="Paper account"
          value={paper.selected ?? ""}
          onChange={(e) => selectAccount(e.currentTarget.value)}
        >
          <For each={paper.accounts}>
            {(a) => (
              <option value={a.id}>
                {a.name} · {a.config.currency}
              </option>
            )}
          </For>
        </select>
        <div class="pa-menu-wrap">
          <button
            type="button"
            class="pa-icon"
            aria-label="Account actions"
            aria-expanded={menu()}
            onClick={() => setMenu(!menu())}
          >
            <Icon name="dots" />
          </button>
          <Show when={menu()}>
            <div class="pa-menu" role="menu">
              <For each={items}>
                {(it) => (
                  <button
                    type="button"
                    role="menuitem"
                    classList={{ danger: it.danger }}
                    disabled={it.needsAccount && !selectedAccount()}
                    onClick={() => open(it.id)}
                  >
                    {it.label}
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
      </Show>
      <Switch>
        <Match when={dialog() === "new"}>
          <AccountDialog sheet={props.touch} onClose={() => setDialog()} />
        </Match>
        <Match when={dialog() && selectedAccount()}>
          {(acc) => (
            <Switch>
              <Match when={dialog() === "edit"}>
                <AccountDialog
                  sheet={props.touch}
                  account={acc()}
                  onClose={() => setDialog()}
                />
              </Match>
              <Match when={dialog() === "deposit" || dialog() === "withdraw"}>
                <BalanceDialog
                  sheet={props.touch}
                  account={acc()}
                  withdraw={dialog() === "withdraw"}
                  onClose={() => setDialog()}
                />
              </Match>
              <Match when={dialog() === "reset"}>
                <ResetDialog
                  sheet={props.touch}
                  account={acc()}
                  onClose={() => setDialog()}
                />
              </Match>
              <Match when={dialog() === "delete"}>
                <DeleteAccountDialog
                  sheet={props.touch}
                  account={acc()}
                  onClose={() => setDialog()}
                />
              </Match>
            </Switch>
          )}
        </Match>
      </Switch>
    </div>
  );
}
