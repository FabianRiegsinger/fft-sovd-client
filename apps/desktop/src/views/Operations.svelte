<script lang="ts">
  // Operations of the selected entity: run one, follow it, see its result
  // (`fft-sovd operations list|run|stop`).
  import { api, errorText, parseParameters, type OperationSummary } from "../lib/api";
  import type { EntityRef } from "../lib/flash";

  let { entity }: { entity: EntityRef } = $props();

  const POLL_MS = 500;

  interface Run {
    status: string; // running | completed | failed | error
    execution?: string;
    started: number;
    elapsed: number;
    parameters?: unknown;
    error?: string;
  }

  let ops = $state<OperationSummary[] | null>(null);
  let loadError = $state<string | null>(null);
  let inputs = $state<Record<string, string>>({});
  let runs = $state<Record<string, Run>>({});
  let timers: ReturnType<typeof setInterval>[] = [];

  const key = (e: EntityRef) => `${e.kind}/${e.id}`;
  let current = "";

  $effect(() => {
    const e = entity;
    current = key(e);
    ops = null;
    loadError = null;
    runs = {};
    inputs = {};
    api.listOperations(e).then(
      (list) => { if (current === key(e)) ops = list; },
      (err) => { if (current === key(e)) loadError = errorText(err); },
    );
    return () => {
      timers.forEach(clearInterval);
      timers = [];
    };
  });

  async function run(op: OperationSummary) {
    const e = entity;
    let parameters: unknown;
    try {
      parameters = parseParameters(inputs[op.id] ?? "");
    } catch (err) {
      runs[op.id] = { status: "error", started: Date.now(), elapsed: 0, error: `Parameters: ${errorText(err)}` };
      return;
    }
    const started = Date.now();
    runs[op.id] = { status: "running", started, elapsed: 0 };
    try {
      const s = await api.startOperation(e, op.id, parameters);
      if (current !== key(e)) return;
      if (s.kind === "done") {
        runs[op.id] = { status: "completed", started, elapsed: Date.now() - started, parameters: s.parameters };
        return;
      }
      runs[op.id].execution = s.id;
      follow(e, op.id, s.id, started);
    } catch (err) {
      if (current === key(e)) runs[op.id] = { status: "error", started, elapsed: Date.now() - started, error: errorText(err) };
    }
  }

  function follow(e: EntityRef, id: string, execution: string, started: number) {
    let busy = false;
    const timer = setInterval(async () => {
      if (busy) return;
      busy = true;
      try {
        const st = await api.operationStatus(e, id, execution);
        if (current !== key(e)) return;
        const r = runs[id];
        if (!r || r.execution !== execution) return clearInterval(timer);
        r.elapsed = Date.now() - started;
        if (st.status !== "running") {
          clearInterval(timer);
          r.status = st.status;
          r.parameters = st.parameters;
          r.error = st.error?.map((x) => x.error?.message ?? JSON.stringify(x)).join("; ");
        }
      } catch (err) {
        clearInterval(timer);
        if (runs[id]) runs[id] = { ...runs[id], status: "error", error: errorText(err) };
      } finally {
        busy = false;
      }
    }, POLL_MS);
    timers.push(timer);
  }

  async function stop(op: OperationSummary) {
    const r = runs[op.id];
    if (!r?.execution) return;
    try {
      await api.stopOperation(entity, op.id, r.execution);
    } catch (err) {
      r.error = errorText(err);
    }
  }

  function secs(ms: number) {
    return `${(ms / 1000).toFixed(1)} s`;
  }

  function summary(p: unknown): string | null {
    if (p && typeof p === "object" && "result" in p) return String((p as { result: unknown }).result);
    return null;
  }
</script>

<div class="card">
  <div class="section-head"><h2>Operations</h2></div>
  {#if loadError}
    <p class="error small">{loadError}</p>
  {:else if ops === null}
    <p class="muted small">Loading…</p>
  {:else if ops.length === 0}
    <p class="muted small">No operations.</p>
  {:else}
    <ul>
      {#each ops as op (op.id)}
        {@const r = runs[op.id]}
        <li>
          <div class="row">
            <div class="what">
              <span class="name">{op.name || op.id}</span>
              <span class="mono muted id">{op.id}</span>
              <span class="tag">{op.asynchronous_execution ? "async" : "sync"}</span>
              {#if op.proximity_proof_required}<span class="tag warn">proximity proof</span>{/if}
            </div>
            <input
              class="params mono"
              placeholder="parameters: key=value or JSON"
              bind:value={inputs[op.id]}
              spellcheck="false"
              disabled={r?.status === "running"}
            />
            {#if r?.status === "running" && r.execution}
              <button class="mini" onclick={() => stop(op)}>Stop</button>
            {:else}
              <button class="mini primary" onclick={() => run(op)} disabled={r?.status === "running"}
                title="fft-sovd operations run {entity.kind}s/{entity.id} {op.id}">Run</button>
            {/if}
          </div>
          {#if r}
            <div class="result">
              <span class="pill {r.status}">{r.status === "error" ? "error" : r.status}</span>
              {#if r.status === "running"}
                <span class="muted">running{r.execution ? ` (${r.execution})` : ""}…</span>
              {:else}
                <span class="muted">after {secs(r.elapsed)}{r.execution ? ` · ${r.execution}` : ""}</span>
                {#if summary(r.parameters)}<span class="mono">{summary(r.parameters)}</span>{/if}
              {/if}
              {#if r.error}<span class="error">{r.error}</span>{/if}
            </div>
            {#if r.parameters !== undefined && r.parameters !== null && r.status !== "running"}
              <pre class="mono">{JSON.stringify(r.parameters, null, 2)}</pre>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .card { padding: 14px 16px; }
  .card h2 { font-size: 15px; }
  .section-head { display: flex; justify-content: space-between; align-items: baseline; margin-bottom: 8px; }
  .small { font-size: 12.5px; margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  li { padding: 8px 10px; border-radius: 12px; background: var(--surface-2); }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 10px; }
  .what { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; }
  .name { font-weight: 600; font-size: 13.5px; }
  .id { font-size: 11px; }
  .tag {
    font-size: 10.5px; padding: 1px 7px; border-radius: 999px;
    border: 1px solid var(--glass-border); color: var(--text-muted);
  }
  .tag.warn { color: var(--warn); }
  .params { order: 3; flex: 1 1 100%; width: auto; height: 28px; font-size: 11.5px; padding: 0 10px; }
  .mini { height: 28px; padding: 0 14px; font-size: 12px; }
  .result { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-top: 8px; font-size: 12.5px; }
  .pill { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 999px; background: var(--glass-strong); }
  .pill.completed { background: color-mix(in srgb, var(--ok) 18%, transparent); color: var(--ok); }
  .pill.failed, .pill.error { background: color-mix(in srgb, var(--danger) 16%, transparent); color: var(--danger); }
  .pill.running { color: var(--accent); }
  .error { color: var(--danger); }
  pre {
    margin: 6px 0 2px; padding: 8px 10px; overflow: auto; font-size: 11.5px; max-height: 180px;
    background: var(--glass-strong); border: 1px solid var(--glass-border); border-radius: var(--radius-sm);
  }
</style>
