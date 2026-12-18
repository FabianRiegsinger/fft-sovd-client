<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api, errorText, type Component } from "../lib/api";
  import {
    formatBytes,
    isFinal,
    onFlashProgress,
    pickPackage,
    type EntityKind,
    type FlashEvent,
    type FlashMode,
    type FlashStage,
  } from "../lib/flash";

  // ── Form ────────────────────────────────────────────────────────────────
  let packagePath = $state("");
  let targetEntity = $state("");
  let mode = $state<FlashMode>("stepwise");
  let showAdvanced = $state(false);
  // GUESS: defaults match the OpenSOVD updates example server.
  let uploadKind = $state<EntityKind>("app");
  let uploadId = $state("update-example");
  let category = $state("updates");
  let updateId = $state("");

  // Offer the server's components as targets; typing any id still works.
  let components = $state<Component[]>([]);
  api.listComponents().then((c) => (components = c)).catch(() => {});

  // Installed software version of the target, read from its `sw.version`.
  // undefined = not known yet, null = the ECU does not report one.
  let installedVersion = $state<string | null | undefined>(undefined);
  let versionTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const target = targetEntity.trim();
    installedVersion = undefined;
    clearTimeout(versionTimer);
    if (!target) return;
    versionTimer = setTimeout(async () => {
      const v = await api.softwareVersion(target).catch(() => null);
      if (targetEntity.trim() === target) installedVersion = v;
    }, 300);
  });

  // Before/after for the run shown in the progress card.
  let flashed = $state<{ target: string; before: string | null | undefined; after?: string | null } | null>(null);

  const packageName = $derived(packagePath.split(/[\\/]/).pop() ?? "");
  const canStart = $derived(packagePath !== "" && targetEntity.trim() !== "" && uploadId.trim() !== "");

  // ── Run state ───────────────────────────────────────────────────────────
  let current = $state<FlashEvent | null>(null);
  let log = $state<{ at: string; stage: FlashStage; text: string }[]>([]);
  let startError = $state<string | null>(null);
  let cancelling = $state(false);
  const running = $derived(current !== null && !isFinal(current.stage));

  const steps: { stage: FlashStage[]; label: string }[] = [
    { stage: ["hashing", "uploading"], label: "Upload" },
    { stage: ["registering"], label: "Register" },
    { stage: ["preparing"], label: "Prepare" },
    { stage: ["executing"], label: "Flash" },
    { stage: ["completed"], label: "Done" },
  ];
  // Furthest step reached, so a failure still shows where it stopped.
  let reached = $state(-1);

  function stepState(i: number): "done" | "active" | "failed" | "todo" {
    if (!current) return "todo";
    const s = current.stage;
    if (s === "completed") return "done";
    if (i < reached) return "done";
    if (i === reached) return s === "failed" || s === "cancelled" ? "failed" : "active";
    return "todo";
  }

  let unlisten: (() => void) | undefined;
  onMount(async () => {
    unlisten = await onFlashProgress((e) => {
      const idx = steps.findIndex((s) => s.stage.includes(e.stage));
      if (idx > reached) reached = idx;
      // Final events carry 0 % overall; keep the bar where it stopped.
      current = isFinal(e.stage) && e.stage !== "completed" && current
        ? { ...e, overallPercent: current.overallPercent }
        : e;
      if (isFinal(e.stage)) {
        cancelling = false;
        readVersionAfter();
      }
      const text = e.message ?? e.stage;
      const last = log[log.length - 1];
      if (!last || last.text !== text || last.stage !== e.stage) {
        log = [...log, { at: new Date().toLocaleTimeString(), stage: e.stage, text }];
      }
    });
  });
  onDestroy(() => unlisten?.());

  async function readVersionAfter() {
    const run = flashed;
    if (!run) return;
    const after = await api.softwareVersion(run.target).catch(() => null);
    if (flashed === run) {
      flashed = { ...run, after };
      if (targetEntity.trim() === run.target) installedVersion = after;
    }
  }

  async function browse() {
    const p = await pickPackage();
    if (p) packagePath = p;
  }

  async function start() {
    startError = null;
    flashed = { target: targetEntity.trim(), before: installedVersion };
    log = [];
    reached = -1;
    current = {
      stage: "hashing", overallPercent: 0, stagePercent: null, message: "Starting",
      bytesSent: null, bytesTotal: null, entities: [], updateId: null,
    };
    try {
      await api.flashStart({
        package: packagePath,
        uploadTo: { kind: uploadKind, id: uploadId.trim() },
        category: category.trim() || "updates",
        updateId: updateId.trim() || null,
        targetEntity: targetEntity.trim(),
        mode,
      });
    } catch (e) {
      current = null;
      startError = errorText(e);
    }
  }

  async function cancel() {
    cancelling = true;
    await api.flashCancel();
  }

  function reset() {
    current = null;
    flashed = null;
    log = [];
    reached = -1;
  }
</script>

<section class="flash">
  <header>
    <h1>Flash</h1>
    <p class="muted">Upload a software package and install it on an ECU over SOVD.</p>
  </header>

  <div class="card">
    <div class="field">
      <span class="label">Package</span>
      <div class="file" class:empty={!packagePath}>
        {#if packagePath}
          <div class="file-name" title={packagePath}>{packageName}</div>
          <div class="file-path">{packagePath}</div>
        {:else}
          <div class="file-hint">No package selected</div>
        {/if}
        <button class="secondary" onclick={browse} disabled={running}>Choose file…</button>
      </div>
    </div>

    <div class="row">
      <label class="field grow">
        <span class="label">Target ECU</span>
        <input placeholder="Component id, e.g. ecu1" list="flash-components" bind:value={targetEntity} disabled={running} />
        <datalist id="flash-components">
          {#each components as c}<option value={c.id}>{c.name}</option>{/each}
        </datalist>
        <span class="hint">
          {#if installedVersion}Installed software <code>{installedVersion}</code>{:else}&nbsp;{/if}
        </span>
      </label>
      <div class="field">
        <span class="label">Mode</span>
        <div class="segmented" role="radiogroup">
          <button role="radio" aria-checked={mode === "stepwise"} class:on={mode === "stepwise"}
            onclick={() => (mode = "stepwise")} disabled={running}>Prepare, then flash</button>
          <button role="radio" aria-checked={mode === "automated"} class:on={mode === "automated"}
            onclick={() => (mode = "automated")} disabled={running}>Automated</button>
        </div>
      </div>
    </div>

    <button class="disclosure" onclick={() => (showAdvanced = !showAdvanced)} aria-expanded={showAdvanced}>
      <span class="chev" class:open={showAdvanced}>›</span> Advanced
    </button>
    {#if showAdvanced}
      <div class="row advanced">
        <label class="field">
          <span class="label">Upload to</span>
          <select bind:value={uploadKind} disabled={running}>
            <option value="app">App</option>
            <option value="component">Component</option>
            <option value="area">Area</option>
          </select>
        </label>
        <label class="field grow">
          <span class="label">Entity id</span>
          <input bind:value={uploadId} disabled={running} />
        </label>
        <label class="field">
          <span class="label">Bulk-data category</span>
          <input bind:value={category} disabled={running} />
        </label>
        <label class="field grow">
          <span class="label">Update id</span>
          <input placeholder="automatic: file name + time" bind:value={updateId} disabled={running} />
        </label>
      </div>
    {/if}

    <div class="actions">
      {#if startError}<span class="error-text">{startError}</span>{/if}
      {#if running}
        <button class="secondary" onclick={cancel} disabled={cancelling}>
          {cancelling ? "Stopping…" : "Cancel"}
        </button>
      {:else}
        <button class="primary" onclick={start} disabled={!canStart}>Start flashing</button>
      {/if}
    </div>
  </div>

  {#if current}
    <div class="card progress" data-stage={current.stage}>
      <ol class="stepper">
        {#each steps as step, i}
          <li class={stepState(i)}>
            <span class="dot">
              {#if stepState(i) === "done"}✓{:else if stepState(i) === "failed"}✕{:else}{i + 1}{/if}
            </span>
            <span class="step-label">{step.label}</span>
          </li>
        {/each}
      </ol>

      <div class="bar-head">
        <span class="status-text">
          {#if current.stage === "completed"}Update installed
          {:else if current.stage === "failed"}Update failed
          {:else if current.stage === "cancelled"}Stopped
          {:else}{current.message ?? "Working"}{/if}
        </span>
        <span class="pct">{Math.round(current.overallPercent)}%</span>
      </div>
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100"
        aria-valuenow={Math.round(current.overallPercent)}>
        <div class="fill" class:indeterminate={running && current.stagePercent === null}
          style:width={`${current.overallPercent}%`}></div>
      </div>
      <div class="meta">
        {#if current.stage === "uploading" && current.bytesTotal}
          {formatBytes(current.bytesSent ?? 0)} of {formatBytes(current.bytesTotal)}
        {:else if current.updateId}
          Update <code>{current.updateId}</code>
        {/if}
      </div>

      {#if current.stage === "failed" || current.stage === "cancelled"}
        <div class="banner {current.stage}">{current.message}</div>
      {/if}

      {#if flashed && flashed.after !== undefined && (flashed.before || flashed.after)}
        <div class="versions" class:changed={flashed.after !== flashed.before}>
          <span class="ver-label">{flashed.target} software</span>
          {#if flashed.after === flashed.before}
            <code>{flashed.after}</code><span class="ver-note">unchanged</span>
          {:else}
            <code class="old">{flashed.before ?? "unknown"}</code>
            <span class="arrow" aria-label="changed to">→</span>
            <code class="new">{flashed.after ?? "unknown"}</code>
          {/if}
        </div>
      {/if}

      {#if current.entities.length > 0}
        <ul class="entities">
          {#each current.entities as ent}
            <li>
              <span class="ent-name">{ent.entity}</span>
              <div class="mini-bar" class:complete={ent.status === "completed"} class:failed={ent.status === "failed"}>
                <div style:width={`${ent.status === "completed" ? 100 : (ent.progress ?? 0)}%`}></div>
              </div>
              <span class="ent-status">{ent.status === "inProgress" ? `${ent.progress ?? 0}%` : ent.status}</span>
            </li>
          {/each}
        </ul>
      {/if}

      <details class="log">
        <summary>Activity ({log.length})</summary>
        <ul>
          {#each log as entry}
            <li><time>{entry.at}</time><span>{entry.text}</span></li>
          {/each}
        </ul>
      </details>

      {#if !running}
        <div class="actions"><button class="secondary" onclick={reset}>Done</button></div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .flash {
    --c-bg: var(--surface);
    --c-fg: var(--text);
    --c-muted: var(--text-muted);
    --c-line: var(--border);
    --c-accent: var(--accent);
    --c-ok: var(--ok);
    --c-bad: var(--danger);
    --c-soft: var(--surface-2);
    max-width: 760px;
    color: var(--c-fg);
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  header p { margin: 6px 0 0; }

  .card {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .row { display: flex; gap: 16px; flex-wrap: wrap; align-items: flex-end; }
  .grow { flex: 1 1 180px; }
  .field { display: flex; flex-direction: column; gap: 6px; }
  .label { font-size: 12px; font-weight: 500; color: var(--c-muted); text-transform: uppercase; letter-spacing: 0.04em; }

  input, select { height: 36px; }
  select {
    font: inherit; color: var(--c-fg); background: var(--c-bg); padding: 0 8px;
    border: 1px solid var(--c-line); border-radius: var(--radius-sm);
  }

  .file {
    display: grid; grid-template-columns: 1fr auto; grid-template-rows: auto auto; column-gap: 12px;
    align-items: center; padding: 12px 14px; border: 1px dashed var(--c-line); border-radius: 8px; background: var(--c-soft);
  }
  .file button { grid-row: 1 / span 2; grid-column: 2; }
  .file-name { font-weight: 500; font-size: 14px; }
  .file-path { font-size: 12px; color: var(--c-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .file-hint { color: var(--c-muted); font-size: 14px; grid-row: 1 / span 2; }

  .actions button, .file button { height: 36px; }
  .primary { font-weight: 500; }

  .segmented { display: inline-flex; border: 1px solid var(--c-line); border-radius: 8px; padding: 2px; background: var(--c-soft); }
  .segmented button { border: 0; height: 30px; padding: 0 12px; background: transparent; color: var(--c-muted); border-radius: 6px; }
  .segmented button.on { background: var(--c-bg); color: var(--c-fg); box-shadow: 0 1px 2px rgb(0 0 0 / 0.08); }

  .disclosure { align-self: flex-start; background: none; border: 0; padding: 0; color: var(--c-muted); font-size: 13px; }
  .disclosure:hover:not(:disabled) { background: none; color: var(--c-fg); }
  .chev { display: inline-block; transition: transform 0.15s; }
  .chev.open { transform: rotate(90deg); }
  .advanced { padding-top: 4px; }

  .actions { display: flex; justify-content: flex-end; align-items: center; gap: 12px; }
  .error-text { color: var(--c-bad); font-size: 13px; margin-right: auto; }

  .stepper { list-style: none; display: flex; margin: 0; padding: 0; }
  .stepper li { flex: 1; display: flex; flex-direction: column; align-items: center; gap: 6px; position: relative; font-size: 12px; color: var(--c-muted); }
  .stepper li + li::before {
    content: ""; position: absolute; top: 12px; right: 50%; width: 100%; height: 2px; background: var(--c-line); z-index: 0;
  }
  .stepper li.done + li::before, .stepper li.done + li.active::before, .stepper li.done + li.failed::before { background: var(--c-ok); }
  .dot {
    position: relative; z-index: 1; width: 26px; height: 26px; border-radius: 50%; display: grid; place-items: center;
    background: var(--c-bg); border: 2px solid var(--c-line); font-weight: 600; font-size: 12px;
  }
  .done .dot { background: var(--c-ok); border-color: var(--c-ok); color: #fff; }
  .active .dot { border-color: var(--c-accent); color: var(--c-accent); }
  .active { color: var(--c-fg); font-weight: 500; }
  .failed .dot { background: var(--c-bad); border-color: var(--c-bad); color: #fff; }

  .bar-head { display: flex; justify-content: space-between; align-items: baseline; font-size: 14px; }
  .status-text { font-weight: 500; }
  .pct { font-variant-numeric: tabular-nums; color: var(--c-muted); }
  .bar { height: 8px; border-radius: 999px; background: var(--c-soft); overflow: hidden; margin-top: -8px; }
  .fill { height: 100%; background: var(--c-accent); border-radius: inherit; transition: width 0.3s ease; position: relative; overflow: hidden; }
  [data-stage="completed"] .fill { background: var(--c-ok); }
  [data-stage="failed"] .fill, [data-stage="cancelled"] .fill { background: var(--c-bad); }
  .fill.indeterminate::after {
    content: ""; position: absolute; inset: 0;
    background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.45), transparent);
    animation: shimmer 1.4s infinite;
  }
  @keyframes shimmer { from { transform: translateX(-100%); } to { transform: translateX(100%); } }
  .meta { font-size: 12px; color: var(--c-muted); min-height: 16px; margin-top: -8px; }
  code { font-family: var(--mono); font-size: 12px; background: var(--c-soft); padding: 1px 5px; border-radius: 4px; }

  .banner { padding: 10px 12px; border-radius: 8px; font-size: 13px; }
  .banner.failed { background: color-mix(in srgb, var(--c-bad) 10%, transparent); color: var(--c-bad); }
  .banner.cancelled { background: var(--c-soft); color: var(--c-muted); }

  .hint { font-size: 12px; color: var(--c-muted); min-height: 18px; margin-top: -2px; }
  .versions {
    display: flex; align-items: center; gap: 10px; flex-wrap: wrap; font-size: 13px;
    padding: 10px 12px; border-radius: 8px; background: var(--c-soft);
  }
  .versions.changed { background: color-mix(in srgb, var(--c-ok) 10%, transparent); }
  .ver-label { color: var(--c-muted); margin-right: 4px; }
  .versions code { background: var(--c-bg); }
  .versions code.old { color: var(--c-muted); text-decoration: line-through; }
  .versions code.new { color: var(--c-ok); font-weight: 600; }
  .arrow { color: var(--c-muted); }
  .ver-note { color: var(--c-muted); font-size: 12px; }
  .entities { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .entities li { display: grid; grid-template-columns: 120px 1fr 80px; align-items: center; gap: 12px; font-size: 13px; }
  .ent-name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; }
  .ent-status { text-align: right; color: var(--c-muted); font-variant-numeric: tabular-nums; }
  .mini-bar { height: 4px; background: var(--c-soft); border-radius: 999px; overflow: hidden; }
  .mini-bar div { height: 100%; background: var(--c-accent); transition: width 0.3s; }
  .mini-bar.complete div { background: var(--c-ok); }
  .mini-bar.failed div { background: var(--c-bad); }

  .log summary { cursor: pointer; font-size: 13px; color: var(--c-muted); }
  .log ul { list-style: none; margin: 8px 0 0; padding: 0; max-height: 180px; overflow: auto; font-size: 12px; }
  .log li { display: flex; gap: 12px; padding: 3px 0; border-bottom: 1px solid var(--c-soft); }
  .log time { color: var(--c-muted); font-variant-numeric: tabular-nums; flex: none; }
</style>
