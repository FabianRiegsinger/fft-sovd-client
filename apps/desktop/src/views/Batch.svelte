<script lang="ts">
  // Batch card: flash several ECUs one after the other from a plan, the same
  // plans `fft-sovd batch` runs. Steps come from the flash form ("Add") or a
  // plan file ("Open…").
  import { onDestroy, onMount } from "svelte";
  import { errorText } from "../lib/api";
  import { refreshSummary, vehicle } from "../lib/connection.svelte";
  import { flashTargets, prefs } from "../lib/settings.svelte";
  import {
    batchApi,
    emptyPlan,
    fileName,
    onBatchEvent,
    type BatchPlan,
    type BatchReport,
    type StepResult,
  } from "../lib/batch";
  import type { FlashEvent, FlashMode } from "../lib/flash";

  let { draft }: { draft: { package: string; target: string; mode: FlashMode } } = $props();

  let plan = $state<BatchPlan>(emptyPlan());
  let planPath = $state<string | null>(null);
  let dirty = $state(false);
  let error = $state<string | null>(null);
  let confirming = $state(false);

  // Run state, by step index.
  let running = $state(false);
  let cancelling = $state(false);
  let active = $state<number | null>(null);
  let live = $state<FlashEvent | null>(null);
  let results = $state<Record<number, StepResult>>({});
  let report = $state<BatchReport | null>(null);

  const canAdd = $derived(draft.package !== "" && draft.target.trim() !== "" && !running);
  const title = $derived(plan.name || (planPath ? fileName(planPath).replace(/\.json$/i, "") : "Batch"));

  function add() {
    plan.steps.push({ package: draft.package, target: draft.target.trim(), mode: draft.mode });
    dirty = true;
    clearRun();
  }

  function remove(i: number) {
    plan.steps.splice(i, 1);
    dirty = true;
    clearRun();
  }

  function move(i: number, by: number) {
    const j = i + by;
    if (j < 0 || j >= plan.steps.length) return;
    const [s] = plan.steps.splice(i, 1);
    plan.steps.splice(j, 0, s);
    dirty = true;
    clearRun();
  }

  function clearRun() {
    results = {};
    report = null;
    active = null;
    live = null;
  }

  async function openPlan() {
    error = null;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({
      multiple: false,
      directory: false,
      title: "Open a batch plan",
      filters: [{ name: "Batch plan", extensions: ["json"] }],
    });
    if (typeof picked !== "string") return;
    try {
      plan = await batchApi.open(picked);
      planPath = picked;
      dirty = false;
      clearRun();
    } catch (e) {
      error = errorText(e);
    }
  }

  async function savePlan() {
    error = null;
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({
      title: "Save batch plan",
      defaultPath: planPath ?? "plan.json",
      filters: [{ name: "Batch plan", extensions: ["json"] }],
    });
    if (!path) return;
    try {
      await batchApi.save(path, $state.snapshot(plan));
      planPath = path;
      dirty = false;
    } catch (e) {
      error = errorText(e);
    }
  }

  function requestRun() {
    if (prefs.value?.flash.confirm ?? true) confirming = true;
    else run();
  }

  async function run() {
    confirming = false;
    error = null;
    clearRun();
    running = true;
    try {
      await batchApi.start($state.snapshot(plan), flashTargets());
    } catch (e) {
      running = false;
      error = errorText(e);
    }
  }

  async function cancel() {
    cancelling = true;
    await batchApi.cancel();
  }

  let unlisten: (() => void) | undefined;
  onMount(async () => {
    unlisten = await onBatchEvent((e) => {
      switch (e.kind) {
        case "stepStarted":
          running = true;
          active = e.index;
          live = null;
          break;
        case "progress":
          if (!e.event.detail) live = e.event;
          break;
        case "stepFinished":
          results[e.result.index] = e.result;
          if (e.result.status !== "skipped") {
            refreshSummary(e.result.target);
            if (vehicle.selected === e.result.target) vehicle.revision++;
          }
          break;
        case "finished":
          report = e.report;
          running = false;
          cancelling = false;
          active = null;
          vehicle.updatesRevision++;
          break;
      }
    });
  });
  onDestroy(() => unlisten?.());

  type RowState = StepResult["status"] | "running" | "queued" | "idle";
  function stepState(i: number): RowState {
    const r = results[i];
    if (r) return r.status;
    if (active === i) return "running";
    return running ? "queued" : "idle";
  }

  function count(status: StepResult["status"]): number {
    return report?.steps.filter((s) => s.status === status).length ?? 0;
  }
  const secs = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
</script>

<div class="card batch">
  <div class="head">
    <h2>{title}{#if dirty}<span class="muted dirty" title="Not saved">•</span>{/if}</h2>
    <span class="tools">
      <button class="mini" onclick={openPlan} disabled={running}>Open…</button>
      <button class="mini" onclick={savePlan} disabled={running || plan.steps.length === 0}>Save…</button>
    </span>
  </div>

  {#if plan.steps.length === 0}
    <p class="muted empty">
      Flash several ECUs in one run. Choose a package and target above, then
      <strong>Add to batch</strong>, or open a plan file (the same format as <code>fft-sovd batch</code>).
    </p>
  {:else}
    <ol class="steps">
      {#each plan.steps as step, i}
        {@const r = results[i]}
        {@const st = stepState(i)}
        <li class={st}>
          <span class="num">{#if st === "completed"}✓{:else if st === "failed" || st === "cancelled"}✕{:else}{i + 1}{/if}</span>
          <div class="what">
            <div class="line">
              <span class="target">{step.target}</span>
              <span class="arrow">←</span>
              <span class="mono pkg" title={step.package}>{fileName(step.package)}</span>
            </div>
            {#if st === "running" && live}
              <div class="mini-bar"><div style:width={`${live.overallPercent}%`}></div></div>
              <div class="sub">{live.message ?? live.stage}</div>
            {:else if r && r.status === "completed"}
              <div class="sub">{r.before ?? "?"} → <strong>{r.after ?? "?"}</strong> · {secs(r.elapsedMs)}</div>
            {:else if r?.error}
              <div class="sub error">{r.error}</div>
            {:else if r?.status === "skipped"}
              <div class="sub">skipped</div>
            {:else}
              <label class="sub expect">
                expect
                <input placeholder="any version" bind:value={step.expectVersion} disabled={running}
                  oninput={() => (dirty = true)} />
              </label>
            {/if}
          </div>
          {#if !running}
            <span class="row-tools">
              <button class="mini icon" title="Move up" onclick={() => move(i, -1)} disabled={i === 0}>↑</button>
              <button class="mini icon" title="Move down" onclick={() => move(i, 1)} disabled={i === plan.steps.length - 1}>↓</button>
              <button class="mini icon" title="Remove" onclick={() => remove(i)}>✕</button>
            </span>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}

  {#if report}
    <div class="summary" class:ok={count("completed") === report.steps.length}>
      Done in {secs(report.elapsedMs)}: {count("completed")} completed{#if count("failed") + count("cancelled")}, {count("failed") + count("cancelled")} failed{/if}{#if count("skipped")}, {count("skipped")} skipped{/if}
    </div>
  {/if}

  {#if confirming}
    <div class="confirm" role="alertdialog" aria-label="Confirm batch">
      <p>
        Flash <strong>{plan.steps.length} ECU{plan.steps.length === 1 ? "" : "s"}</strong> one after the other
        ({plan.steps.map((s) => s.target).join(", ")})? Each ECU is reprogrammed.
      </p>
      <div class="actions">
        <button onclick={() => (confirming = false)}>Cancel</button>
        <button class="primary" onclick={run}>Flash all</button>
      </div>
    </div>
  {:else}
    <div class="actions">
      {#if error}<span class="error-text">{error}</span>{/if}
      <label class="toggle">
        <input type="checkbox" bind:checked={plan.continueOnError} disabled={running} onchange={() => (dirty = true)} />
        Continue after a failure
      </label>
      <button onclick={add} disabled={!canAdd} title="Add the package and target from the form above">Add to batch</button>
      {#if running}
        <button class="secondary" onclick={cancel} disabled={cancelling}>{cancelling ? "Stopping…" : "Stop"}</button>
      {:else}
        <button class="primary" onclick={requestRun} disabled={plan.steps.length === 0}>Run batch</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .batch { display: flex; flex-direction: column; gap: 12px; padding: 16px 18px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .head h2 { margin: 0; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tools { flex: none; }
  .dirty { margin-left: 6px; }
  .tools { display: flex; gap: 6px; }
  .row-tools { display: flex; gap: 2px; flex: none; }
  .empty { margin: 0; font-size: 13px; }
  .steps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .steps li { display: flex; align-items: center; gap: 8px; padding: 8px 8px 8px 10px; border-radius: 12px;
    background: var(--surface-2); border: 1px solid transparent; }
  .steps li.running { border-color: color-mix(in srgb, var(--accent) 45%, transparent); }
  .steps li.failed, .steps li.cancelled { border-color: color-mix(in srgb, var(--danger) 40%, transparent); }
  .steps li.skipped, .steps li.queued { opacity: 0.6; }
  .num { flex: none; width: 22px; height: 22px; border-radius: 50%; display: grid; place-items: center;
    font-size: 11px; font-weight: 600; background: var(--surface); }
  .completed .num { background: var(--ok); color: white; }
  .failed .num, .cancelled .num { background: var(--danger); color: white; }
  .running .num { background: var(--accent); color: white; }
  .what { flex: 1 1 0; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .line { display: flex; align-items: baseline; gap: 6px; min-width: 0; font-size: 13px; }
  .target { font-weight: 600; }
  .arrow { color: var(--text-muted); }
  .pkg { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 12px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub.error { color: var(--danger); white-space: normal; }
  .expect { display: flex; align-items: center; gap: 6px; }
  .expect input { padding: 2px 8px; font-size: 12px; width: 110px; }
  .mini-bar { height: 4px; border-radius: 2px; background: var(--surface); overflow: hidden; }
  .mini-bar > div { height: 100%; background: var(--accent); transition: width 0.3s; }
  .icon { width: 26px; height: 26px; padding: 0; font-size: 12px; display: grid; place-items: center; }
  .summary { font-size: 13px; padding: 8px 12px; border-radius: 10px;
    background: color-mix(in srgb, var(--danger) 10%, transparent); }
  .summary.ok { background: color-mix(in srgb, var(--ok) 14%, transparent); }
  .confirm { display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; border-radius: 14px;
    background: color-mix(in srgb, var(--accent) 12%, transparent); border: 1px solid color-mix(in srgb, var(--accent) 35%, transparent); }
  .confirm p { margin: 0; font-size: 13px; }
  .actions { display: flex; align-items: center; justify-content: flex-end; gap: 8px; flex-wrap: wrap; }
  .toggle { display: flex; align-items: center; gap: 6px; font-size: 12.5px; margin-right: auto; }
  .error-text { color: var(--danger); font-size: 12.5px; flex-basis: 100%; text-align: right; }
</style>
