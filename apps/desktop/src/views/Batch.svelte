<script lang="ts">
  // Batch card: flash several ECUs one after the other from a plan, the same
  // plans `fft-sovd batch` runs. Steps come from the flash form ("Add") or a
  // plan file ("Open…"). It also flashes block sets: a folder or .tar.gz of hex
  // files, one per flash block ("Blocks…" or drag and drop anywhere on the
  // window), like `fft-sovd flash-blocks`.
  import { onDestroy, onMount } from "svelte";
  import { errorText } from "../lib/api";
  import { refreshSummary, vehicle } from "../lib/connection.svelte";
  import { flashTargets, prefs } from "../lib/settings.svelte";
  import {
    batchApi,
    blocksApi,
    emptyPlan,
    fileName,
    isArchive,
    onBatchEvent,
    type BatchPlan,
    type BlockSet,
    type HexSummary,
    type BatchReport,
    type StepResult,
  } from "../lib/batch";
  import type { FlashEvent, FlashMode } from "../lib/flash";

  let {
    draft,
    onPackage,
  }: {
    draft: { package: string; target: string; mode: FlashMode };
    /** A single dropped file that is not a block set or plan: use it as the flash package. */
    onPackage?: (path: string) => void;
  } = $props();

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

  // The open block set, when the plan came from one.
  let blocks = $state<{ path: string; set: BlockSet; target: string } | null>(null);
  let opening = $state(false);
  let blockMenu = $state(false);
  let dragging = $state(false);
  const blockProblems = $derived(blocks?.set.problems ?? []);
  // Block ids guessed from a bare hex part of a name must be confirmed.
  const guessed = $derived(blocks?.set.files.filter((f) => f.detection === "hexPart") ?? []);
  let mappingChecked = $state(false);
  $effect(() => {
    // A new or re-mapped set needs a new confirmation.
    void blocks;
    mappingChecked = false;
  });
  const blocksReady = $derived(
    blocks !== null && blockProblems.length === 0 && blocks.target !== "" && plan.steps.length > 0 &&
      (guessed.length === 0 || mappingChecked),
  );

  function hexSpan(h: HexSummary): string {
    const f = (n: number) => "0x" + n.toString(16).toUpperCase().padStart(8, "0");
    return `${f(h.start)}–${f(Math.max(h.start, h.end - 1))}`;
  }

  const canAdd = $derived(draft.package !== "" && draft.target.trim() !== "" && !running && blocks === null);
  const title = $derived(blocks ? "Blocks" : plan.name || (planPath ? fileName(planPath).replace(/\.json$/i, "") : "Batch"));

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

  async function openBlocks(path: string, target = draft.target.trim()) {
    error = null;
    opening = true;
    try {
      const opened = await blocksApi.open(path, target);
      plan = opened.plan;
      planPath = null;
      dirty = false;
      blocks = { path, set: opened.set, target };
      clearRun();
    } catch (e) {
      error = errorText(e);
    } finally {
      opening = false;
    }
  }

  async function pickBlocks(directory: boolean) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({
      multiple: false,
      directory,
      title: directory ? "Open a folder of hex files" : "Open an archive of hex files",
      filters: directory ? undefined : [{ name: "Archive", extensions: ["gz", "tgz", "tar"] }],
    });
    if (typeof picked === "string") await openBlocks(picked);
  }

  function closeBlocks() {
    blocks = null;
    plan = emptyPlan();
    clearRun();
  }

  // Block targets follow the flash form's target: map again when it changes.
  let retarget: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const t = draft.target.trim();
    if (!blocks || running || t === blocks.target) return;
    const path = blocks.path;
    clearTimeout(retarget);
    retarget = setTimeout(() => openBlocks(path, t), 400);
  });

  // Drag and drop anywhere on the window: a folder or archive opens as a
  // block set, a .json as a plan, any other file becomes the flash package.
  async function dropped(paths: string[]) {
    const [path] = paths;
    if (!path || running) return;
    if (paths.length > 1) {
      error = "Drop one folder or archive at a time.";
      return;
    }
    if (/\.json$/i.test(path)) {
      await openPlanFile(path);
      return;
    }
    const kind = isArchive(path) ? "file" : await blocksApi.pathKind(path).catch(() => "missing");
    if (kind === "dir" || isArchive(path)) await openBlocks(path);
    else if (kind === "file") onPackage?.(path);
  }

  async function openPlanFile(picked: string) {
    try {
      plan = await batchApi.open(picked);
      planPath = picked;
      blocks = null;
      dirty = false;
      clearRun();
    } catch (e) {
      error = errorText(e);
    }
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
    await openPlanFile(picked);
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
  let unlistenDrop: (() => void) | undefined;
  onMount(async () => {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    unlistenDrop = await getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter") dragging = !running;
      else if (p.type === "leave") dragging = false;
      else if (p.type === "drop") {
        dragging = false;
        dropped(p.paths);
      }
    });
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
  onDestroy(() => {
    unlisten?.();
    unlistenDrop?.();
    clearTimeout(retarget);
  });

  // The card's backdrop-filter would confine a fixed overlay to the card, so
  // the drop overlay lives on <body>.
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }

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
      <span class="menu-wrap">
        <button class="mini" onclick={() => (blockMenu = !blockMenu)} disabled={running || opening}
          aria-expanded={blockMenu} title="Flash one ECU from hex files, one file per block">Blocks…</button>
        {#if blockMenu}
          <span class="menu" role="menu">
            <button role="menuitem" onclick={() => { blockMenu = false; pickBlocks(true); }}>Folder of hex files…</button>
            <button role="menuitem" onclick={() => { blockMenu = false; pickBlocks(false); }}>Archive (.tar.gz)…</button>
          </span>
        {/if}
      </span>
      {#if blocks}
        <button class="mini" onclick={closeBlocks} disabled={running}>Close</button>
      {:else}
        <button class="mini" onclick={openPlan} disabled={running}>Open…</button>
        <button class="mini" onclick={savePlan} disabled={running || plan.steps.length === 0}>Save…</button>
      {/if}
    </span>
  </div>

  {#if dragging}
    <div class="drop-overlay" aria-hidden="true" use:portal>
      <div>Drop a folder or <code>.tar.gz</code> of hex files to flash its blocks{#if draft.target.trim()}&nbsp;to <strong>{draft.target.trim()}</strong>{/if}</div>
    </div>
  {/if}

  {#if blocks}
    <div class="blocks-head">
      <span class="muted">{blocks.set.archive ? "Archive" : "Folder"}</span>
      <span class="mono src" title={blocks.set.source}>{fileName(blocks.set.source)}</span>
      <span class="muted">→ {blocks.target || "choose a target above"}</span>
    </div>
  {/if}

  {#if plan.steps.length === 0 && !blocks}
    <p class="muted empty">
      Flash several ECUs in one run. Choose a package and target above, then
      <strong>Add to batch</strong>, or open a plan file (the same format as <code>fft-sovd batch</code>).
      To flash one ECU block by block, open or drop a folder or <code>.tar.gz</code> of hex files;
      the hex id in each file name (<code>BCM_0x1A.hex</code>) says which block it is.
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
              {#if blocks?.set.files[i]?.block}
                <span class="block mono" class:guess={blocks.set.files[i].detection === "hexPart"}
                  title={blocks.set.files[i].detection === "hexPart" ? "Guessed from the file name: check it" : ""}>
                  {blocks.set.files[i].block}{blocks.set.files[i].detection === "hexPart" ? "?" : ""}</span>
              {/if}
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
            {:else if blocks}
              <div class="sub">{((blocks.set.files[i]?.size ?? 0) / 1024).toFixed(1)} KiB{#if blocks.set.files[i]?.hex}&nbsp;· <span class="mono">{hexSpan(blocks.set.files[i].hex!)}</span>{/if}{#if blocks.set.files[i]?.name.includes("/")}&nbsp;· in {blocks.set.files[i].name.split("/").slice(0, -1).join("/")}{/if}</div>
            {:else}
              <label class="sub expect">
                expect
                <input placeholder="any version" bind:value={step.expectVersion} disabled={running}
                  oninput={() => (dirty = true)} />
              </label>
            {/if}
          </div>
          {#if !running && !blocks}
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

  {#if blocks && (blockProblems.length > 0 || blocks.set.ignored.length > 0)}
    <div class="block-notes">
      {#if blockProblems.length > 0}
        <p class="problems">Not flashing until this is fixed:</p>
        <ul>
          {#each blockProblems as p}<li class="problem">{p}</li>{/each}
        </ul>
        <p class="muted hint">The block id is the hex number in each file name, e.g. <code>BCM_0x1A.hex</code> or
          <code>BCM_1A.hex</code>. A different naming can be set as a regex in Settings → Block sets.</p>
      {/if}
      {#if blocks.set.ignored.length > 0}
        <details>
          <summary class="muted">{blocks.set.ignored.length} other file{blocks.set.ignored.length === 1 ? "" : "s"} ignored</summary>
          <ul class="mono ignored">{#each blocks.set.ignored as f}<li>{f}</li>{/each}</ul>
        </details>
      {/if}
    </div>
  {/if}

  {#if report}
    <div class="summary" class:ok={count("completed") === report.steps.length}>
      Done in {secs(report.elapsedMs)}: {count("completed")} completed{#if count("failed") + count("cancelled")}, {count("failed") + count("cancelled")} failed{/if}{#if count("skipped")}, {count("skipped")} skipped{/if}
    </div>
  {/if}

  {#if confirming}
    <div class="confirm" role="alertdialog" aria-label="Confirm batch">
      {#if blocks}
        <p>
          Flash <strong>{plan.steps.length} block{plan.steps.length === 1 ? "" : "s"}</strong> of
          {fileName(blocks.set.source)} to <strong>{blocks.target}</strong>, one after the other
          ({blocks.set.files.slice(0, plan.steps.length).map((f) => f.block).join(", ")})? The ECU is reprogrammed.
        </p>
      {:else}
      <p>
        Flash <strong>{plan.steps.length} ECU{plan.steps.length === 1 ? "" : "s"}</strong> one after the other
        ({plan.steps.map((s) => s.target).join(", ")})? Each ECU is reprogrammed.
      </p>
      {/if}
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
      {#if !blocks}
        <button onclick={add} disabled={!canAdd} title="Add the package and target from the form above">Add to batch</button>
      {/if}
      {#if blocks && guessed.length > 0 && !running}
        <label class="toggle guess-ok" title="Block ids marked ? were guessed from the file names">
          <input type="checkbox" bind:checked={mappingChecked} />
          I checked the {guessed.length} guessed block id{guessed.length === 1 ? "" : "s"}
        </label>
      {/if}
      {#if running}
        <button class="secondary" onclick={cancel} disabled={cancelling}>{cancelling ? "Stopping…" : "Stop"}</button>
      {:else}
        {#if blocks}
          <button class="primary" onclick={requestRun} disabled={!blocksReady || opening}
            title={blocks.target ? "" : "Choose the target ECU in the form above"}>
            Flash {plan.steps.length} block{plan.steps.length === 1 ? "" : "s"}
          </button>
        {:else}
          <button class="primary" onclick={requestRun} disabled={plan.steps.length === 0}>Run batch</button>
        {/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .batch { display: flex; flex-direction: column; gap: 12px; padding: 16px 18px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; }
  .head h2 { margin: 0; min-width: 4.5em; max-width: 100%; flex: 0 1 auto; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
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
  .menu-wrap { position: relative; }
  .menu { position: absolute; right: 0; top: calc(100% + 4px); z-index: 20; display: flex; flex-direction: column;
    min-width: 190px; padding: 4px; border-radius: 12px; background: var(--surface); box-shadow: 0 8px 30px rgb(0 0 0 / 0.16); }
  .menu button { text-align: left; background: transparent; border: 0; border-radius: 8px; padding: 7px 10px; font-size: 12.5px; }
  .menu button:hover { background: var(--surface-2); }
  .blocks-head { display: flex; align-items: baseline; gap: 6px; font-size: 12.5px; min-width: 0; }
  .blocks-head .src { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .block.guess { outline: 1px dashed var(--c-warn, #c77700); }
  .block { flex: none; font-size: 11px; font-weight: 600; padding: 1px 6px; border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .block-notes { display: flex; flex-direction: column; gap: 6px; font-size: 12.5px; }
  .block-notes p, .block-notes ul { margin: 0; }
  .block-notes ul { padding-left: 18px; }
  .problems { color: var(--danger); font-weight: 600; }
  .problem { color: var(--danger); }
  .hint { font-size: 12px; }
  .ignored { font-size: 11.5px; color: var(--text-muted); }
  .drop-overlay { position: fixed; inset: 0; z-index: 50; display: grid; place-items: center; pointer-events: none;
    background: color-mix(in srgb, var(--accent) 14%, transparent); backdrop-filter: blur(4px);
    border: 3px dashed color-mix(in srgb, var(--accent) 60%, transparent); }
  .drop-overlay > div { padding: 18px 26px; border-radius: 16px; background: var(--surface); font-size: 15px;
    box-shadow: 0 10px 40px rgb(0 0 0 / 0.18); }
</style>
