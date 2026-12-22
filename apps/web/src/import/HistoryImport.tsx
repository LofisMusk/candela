import { batch, createEffect, createSignal, For, on, onMount, Show } from "solid-js";
import { errorText, isApiError } from "../api";
import { formatDecimal, parseNonNegative } from "../paper/decimal";
import { loadAccounts, paper, putImportedAccount } from "../paper/store";
import { formatDate } from "../settings/model";
import { importPaper, previewPaper, type PaperImportReport } from "./api";
import type { ReadFile } from "./files";
import { Fact, Part, plural, Skipped } from "./parts";
import { uniqueName } from "./scripts";

const localZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
const ZONES = [
  ...new Set(["UTC", localZone(), ...(Intl.supportedValuesOf?.("timeZone") ?? [])]),
];

const money = (v: string, currency: string, sign = false) =>
  `${formatDecimal(v, { decimals: 2, sign })} ${currency}`;

export default function HistoryImport(props: { file: ReadFile; onClose: () => void }) {
  const [timezone, setTimezone] = createSignal(localZone());
  const [balance, setBalance] = createSignal("100000");
  const [name, setName] = createSignal("Imported history");
  const [report, setReport] = createSignal<PaperImportReport>();
  /** `file`: no setting on this page can help. */
  const [error, setError] = createSignal<{ text: string; file: boolean }>();
  const [nameError, setNameError] = createSignal<string>();
  const [busy, setBusy] = createSignal<"preview" | "import">();
  const [done, setDone] = createSignal(false);

  onMount(async () => {
    await loadAccounts();
    const taken = new Set(paper.accounts.map((a) => a.name));
    setName((n) => uniqueName(n, taken));
  });

  const request = () => ({
    content: props.file.text,
    timezone: timezone(),
    name: name().trim(),
    // What cannot be read goes to the server as typed, which refuses it.
    starting_balance: parseNonNegative(balance()) ?? balance().trim(),
  });

  // A slower answer to older settings must not replace a newer one.
  let turn = 0;
  const preview = async () => {
    const mine = ++turn;
    batch(() => {
      setBusy("preview");
      setError(undefined);
    });
    try {
      const r = await previewPaper(request());
      if (mine === turn) setReport(r);
    } catch (err) {
      if (mine === turn)
        batch(() => {
          setReport(undefined);
          setError(problem(err));
        });
    } finally {
      if (mine === turn) setBusy(undefined);
    }
  };
  createEffect(on([timezone, balance], () => void preview()));

  const confirm = async () => {
    turn++;
    batch(() => {
      setBusy("import");
      setError(undefined);
      setNameError(undefined);
    });
    try {
      const r = await importPaper(request());
      batch(() => {
        setReport(r.report);
        // Nothing or conflict: the report says so, nothing was imported.
        if (r.account) {
          putImportedAccount(r.account);
          setDone(true);
        }
      });
    } catch (err) {
      const field = isApiError(err) && err.fieldErrors.find((f) => f.field === "name");
      if (field) setNameError(`The name ${field.message}`);
      else if (isApiError(err, "name_taken"))
        setNameError("You have an account with this name");
      else setError(problem(err));
    } finally {
      setBusy(undefined);
    }
  };

  /** The field is only worth naming when it is one of the inputs. */
  const problem = (err: unknown) => {
    const f = isApiError(err) ? err.fieldErrors[0] : undefined;
    if (!f) return { text: errorText(err), file: isApiError(err, "too_large") };
    const text = f.message.charAt(0).toUpperCase() + f.message.slice(1);
    return f.field === "starting_balance"
      ? { text: `Starting balance: ${f.message}`, file: false }
      : { text, file: f.field === "content" };
  };

  const importable = () =>
    report()?.target === "new_account" || report()?.target === "existing_account";

  return (
    <Part title="Paper trading history" file={props.file.name}>
      <Show when={!done() && !error()?.file}>
        <div class="st-group">
          <label class="st-row im-field">
            <span class="st-row-main">
              <span>Time zone of the file</span>
              <span class="muted">
                The file does not say it; compare a trade you know
              </span>
            </span>
            <select
              class="st-input"
              value={timezone()}
              disabled={busy() === "import"}
              onChange={(e) => setTimezone(e.currentTarget.value)}
            >
              <For each={ZONES}>{(z) => <option value={z}>{z}</option>}</For>
            </select>
          </label>
          <Show when={report()?.target === "new_account" || error()}>
            <label class="st-row im-field">
              <span class="st-row-main">
                <span>Starting balance</span>
                <span class="muted">Before the first order in the file</span>
              </span>
              <input
                class="st-input"
                inputmode="decimal"
                value={balance()}
                disabled={busy() === "import"}
                onChange={(e) => setBalance(e.currentTarget.value)}
              />
            </label>
            <label class="st-row im-field">
              <span class="st-row-main">
                <span>New account</span>
                <Show when={nameError()}>
                  <span class="st-error" role="alert">
                    {nameError()}
                  </span>
                </Show>
              </span>
              <input
                class="st-input"
                maxlength={64}
                value={name()}
                disabled={busy() === "import"}
                aria-invalid={nameError() ? "true" : undefined}
                onInput={(e) => {
                  setName(e.currentTarget.value);
                  setNameError(undefined);
                }}
              />
            </label>
          </Show>
        </div>
      </Show>
      <Show when={error()}>
        <p class="st-error im-hint" role="alert">
          {error()!.text}
        </p>
      </Show>
      <Show when={busy() === "preview" && !report()}>
        <p class="muted im-hint">Reading…</p>
      </Show>
      <Show when={report()}>
        {(r) => <Report report={r()} done={done()} stale={busy() === "preview"} />}
      </Show>
      <div class="st-group st-actions im-actions">
        <Show
          when={!done()}
          fallback={
            <button type="button" class="pd-btn" onClick={props.onClose}>
              Done
            </button>
          }
        >
          <Show when={importable()}>
            <button
              type="button"
              class="pd-btn primary"
              disabled={busy() !== undefined}
              onClick={() => void confirm()}
            >
              {busy() === "import"
                ? "Importing…"
                : `Import ${plural(report()!.orders, "order")}`}
            </button>
          </Show>
          <button
            type="button"
            class="pd-btn"
            disabled={busy() === "import"}
            onClick={props.onClose}
          >
            {importable() ? "Cancel" : "Close"}
          </button>
        </Show>
      </div>
    </Part>
  );
}

function Report(props: { report: PaperImportReport; done: boolean; stale: boolean }) {
  const r = () => props.report;
  const cur = () => r().currency;
  const imports = () => r().target === "new_account" || r().target === "existing_account";
  const verdict = () => {
    const account = r().account?.name;
    if (props.done)
      return `Imported ${plural(r().orders, "order")} into the paper account "${account}".`;
    switch (r().target) {
      case "new_account":
        return `${plural(r().orders, "order")} will go to a new paper account. Your other accounts stay as they are.`;
      case "existing_account":
        return `${plural(r().orders, "new order")} will be added to "${account}", where the first part of this history already is.`;
      case "conflict":
        return `Not imported: ${r().conflict}.`;
      default:
        return r().already_imported > 0
          ? `Everything in this file is already in "${account ?? "your accounts"}".`
          : "This file has no executed orders to import.";
    }
  };
  return (
    <div class="im-report" classList={{ stale: props.stale }} aria-busy={props.stale}>
      <p
        class={r().target === "conflict" ? "im-warn" : props.done ? "im-done" : "im-hint"}
        role="status"
      >
        {verdict()}
      </p>
      <Show when={imports()}>
        <div class="st-group">
          <Fact label="Period">
            {r().first_at != null && r().last_at != null
              ? `${formatDate(r().first_at!)} – ${formatDate(r().last_at!)}`
              : "—"}
          </Fact>
          <Fact label="Realized P&L">{money(r().realized_pnl, cur(), true)}</Fact>
          <Fact label="Commission">{money(r().commission, cur())}</Fact>
          <Fact label="Balance">
            {formatDecimal(r().balance_before, { decimals: 2 })} →{" "}
            {money(r().balance_after, cur())}
          </Fact>
          <Show when={r().target === "new_account"}>
            <Fact label="Leverage">{formatDecimal(r().leverage)}:1</Fact>
          </Show>
          <Fact label="Open positions">
            <Show when={r().positions.length} fallback="None">
              <For each={r().positions}>
                {(p) => (
                  <div>
                    {formatDecimal(p.quantity, { sign: true })} {p.symbol} @{" "}
                    {formatDecimal(p.average_price, { maxDecimals: 8 })}
                  </div>
                )}
              </For>
            </Show>
          </Fact>
          <Show when={r().already_imported > 0}>
            <Fact label="Imported before">{plural(r().already_imported, "order")}</Fact>
          </Show>
          <Show when={r().not_executed > 0}>
            <Fact label="Cancelled or never filled">
              {plural(r().not_executed, "order")}, left out
            </Fact>
          </Show>
        </div>
      </Show>
      <For each={r().warnings}>{(w) => <p class="im-warn">{w}</p>}</For>
      <Show when={imports() && r().symbols.length}>
        <details class="im-details">
          <summary>Symbols ({r().symbols.length})</summary>
          <table class="im-table">
            <thead>
              <tr>
                <th>In the file</th>
                <th>Here</th>
                <th class="n">Orders</th>
                <th class="n">Point value</th>
                <th class="n">P&L</th>
              </tr>
            </thead>
            <tbody>
              <For each={r().symbols}>
                {(s) => (
                  <tr>
                    <td class="im-wrap">{s.source}</td>
                    <td class="im-wrap">{s.symbol}</td>
                    <td class="n">{s.orders}</td>
                    <td class="n">{formatDecimal(s.multiplier)}</td>
                    <td class="n">
                      {formatDecimal(s.realized_pnl, { decimals: 2, sign: true })}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </details>
      </Show>
      <Skipped
        title={props.done ? "Not imported" : "Will not be imported"}
        lines={r().skipped}
        total={r().skipped_total}
      />
    </div>
  );
}
