<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api, errorText, type PackageInfo } from "../lib/api";
  import { hexSpan } from "../lib/batch";
  import Batch from "./Batch.svelte";
  import { refreshSummary, vehicle } from "../lib/connection.svelte";
  import { parseEntity, prefs, flashTargets } from "../lib/settings.svelte";
  import {
    formatBytes,
    isFinal,
    onFlashProgress,
    pickPackage,
    type EntityKind,
    type FlashEvent,
    versionProblem,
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
  let fileSignature = $state("");
  let expectVersion = $state("");
  let updatesOn = $state("");
  let confirming = $state(false);

  // Start from the defaults in Settings; they apply again whenever saved.
  $effect(() => {
    const f = prefs.value?.flash;
    if (!f || running) return;
    mode = f.mode;
    category = f.category;
    // A saved server may bring its own targets.
    const t = flashTargets();
    updatesOn = t.updatesOn;
    const up = parseEntity(t.uploadTo);
    if (up) {
      uploadKind = up.kind;
      uploadId = up.id;
    }
  });
  $effect(() => {
    const d = prefs.value?.appearance.showDetails;
    if (d !== undefined) showDetails = d;
  });
  const checkVersion = $derived(prefs.value?.flash.checkVersion ?? true);

  // The target follows the component selected on the left (not mid-run);
  // typing any id still works.
  $effect(() => {
    const sel = vehicle.selected;
    if (sel && vehicle.selectedKind === "component" && !running) targetEntity = sel;
  });

  // Installed software version of the target, read from its `sw.version`.
  // undefined = not known yet, null = the ECU does not report one.
  let installedVersion = $state<string | null | undefined>(undefined);
  let versionTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const target = targetEntity.trim();
    installedVersion = undefined;
    clearTimeout(versionTimer);
    if (!target || !checkVersion) return;
    versionTimer = setTimeout(async () => {
      const v = await api.softwareVersion(target).catch(() => null);
      if (targetEntity.trim() === target) installedVersion = v;
    }, 300);
  });

  // Before/after for the run shown in the progress card.
  let flashed = $state<{
    target: string;
    before: string | null | undefined;
    after?: string | null;
    expect?: string;
  } | null>(null);

  const packageName = $derived(packagePath.split(/[\\/]/).pop() ?? "");
  const canStart = $derived(packagePath !== "" && targetEntity.trim() !== "" && uploadId.trim() !== "");

  // ── Run state ───────────────────────────────────────────────────────────
  let current = $state<FlashEvent | null>(null);
  type LogEntry = { at: string; elapsed: string; stage: FlashStage; text: string; detail: boolean };
  let log = $state<LogEntry[]>([]);
  let showDetails = $state(true);
  const shownLog = $derived(showDetails ? log : log.filter((l) => !l.detail));
  let logEl = $state<HTMLUListElement | null>(null);
  let copied = $state(false);
  let logFile = $state<string | null>(null);
  api.logFilePath().then((p) => (logFile = p)).catch(() => {});

  function addLog(e: FlashEvent, text: string, detail: boolean) {
    log.push({
      at: new Date().toLocaleTimeString(),
      elapsed: `+${((e.elapsedMs ?? 0) / 1000).toFixed(3)}s`,
      stage: e.stage,
      text,
      detail,
    });
    // Follow the newest line unless the user scrolled up.
    const el = logEl;
    if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 40) {
      queueMicrotask(() => (el.scrollTop = el.scrollHeight));
    }
  }

  async function copyLog() {
    const text = log.map((l) => `${l.at} ${l.elapsed} [${l.stage}] ${l.text}`).join("\n");
    await navigator.clipboard.writeText(text);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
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
      if (e.detail) {
        addLog(e, e.detail, true);
        return;
      }
      const idx = steps.findIndex((s) => s.stage.includes(e.stage));
      if (idx > reached) reached = idx;
      // Final events carry 0 % overall; keep the bar where it stopped.
      current = isFinal(e.stage) && e.stage !== "completed" && current
        ? { ...e, overallPercent: current.overallPercent }
        : e;
      if (isFinal(e.stage)) {
        cancelling = false;
        readVersionAfter();
        vehicle.updatesRevision++;
        if (flashed) {
          const t = flashed.target;
          refreshSummary(t);
          if (vehicle.selected === t) vehicle.revision++;
        }
      }
      const text = e.message ?? e.stage;
      const last = [...log].reverse().find((l) => !l.detail);
      if (!last || last.text !== text || last.stage !== e.stage) addLog(e, text, false);
    });
  });
  onDestroy(() => unlisten?.());

  // Set when the server finished but the version read afterwards says the
  // flash did not take (expected version, or "must change" in Settings).
  const verifyProblem = $derived.by(() => {
    if (!flashed || flashed.after === undefined || current?.stage !== "completed") return null;
    return versionProblem(flashed.target, flashed.before, flashed.after, flashed.expect,
      prefs.value?.flash.requireVersionChange ?? false);
  });

  async function readVersionAfter() {
    const run = flashed;
    if (!run || !(checkVersion || run.expect || prefs.value?.flash.requireVersionChange)) return;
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

  let pkgInfo = $state<PackageInfo | null>(null);
  let pkgError = $state<string | null>(null);

  async function requestStart() {
    if (!(prefs.value?.flash.confirm ?? true)) return start();
    pkgInfo = null;
    pkgError = null;
    confirming = true;
    try {
      pkgInfo = await api.packageInfo(packagePath);
    } catch (e) {
      pkgError = errorText(e);
    }
  }

  const uploadPath = $derived(`${uploadKind}s/${uploadId.trim()}/bulk-data/${category.trim() || "updates"}`);
  const updatesPath = $derived(updatesOn.trim() ? `${updatesOn.trim()}/updates` : "updates (vehicle level)");

  async function start() {
    confirming = false;
    startError = null;
    flashed = { target: targetEntity.trim(), before: installedVersion, expect: expectVersion.trim() || undefined };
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
        updatesEntity: updatesOn.trim() ? parseEntity(updatesOn) : null,
        mode,
        pollIntervalMs: prefs.value?.flash.pollMs ?? 1000,
        phaseTimeoutSecs: prefs.value?.flash.phaseTimeoutSecs || null,
        lostContactSecs: prefs.value?.flash.lostContactSecs ?? 120,
        cleanup: prefs.value?.flash.cleanup ?? true,
        validateHex: prefs.value?.flash.validateHex ?? true,
        fileSignature: fileSignature.trim() || null,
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
 <div class="panes">
 <div class="setup">
  <div class="card">
    <h2>Flash</h2>
    {#if current}
      <div class="run-summary">
        <span class="mono">{packageName}</span><span class="arrow">→</span><span class="mono">{flashed?.target ?? targetEntity}</span>
        <span class="muted">· {mode === "automated" ? "automated" : "prepare, then flash"}</span>
      </div>
    {:else}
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
          {#each vehicle.components as c}<option value={c.id}>{c.name}</option>{/each}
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
        <label class="field grow">
          <span class="label">Updates collection on</span>
          <input placeholder="vehicle level, or e.g. apps/ota_manager" bind:value={updatesOn} disabled={running} />
        </label>
        <label class="field grow">
          <span class="label">File signature</span>
          <input placeholder="automatic: sha256 of the package" bind:value={fileSignature} disabled={running}
            title="Sent as the manifest's file_signature, e.g. a vendor signature" />
        </label>
        <label class="field grow">
          <span class="label">Expected version after</span>
          <input placeholder="any" bind:value={expectVersion} disabled={running}
            title="Count the flash as failed unless the ECU reports this sw.version afterwards" />
        </label>
      </div>
    {/if}

    {/if}
    {#if confirming}
      <div class="confirm" role="alertdialog" aria-label="Confirm flashing">
        <p>
          Flash <strong>{packageName}</strong> to <strong>{targetEntity.trim()}</strong>{#if installedVersion}, which has <code>{installedVersion}</code> installed{/if}?
          The ECU is reprogrammed; once flashing has started it cannot be stopped from here.
        </p>
        <dl class="facts">
          <dt>Target</dt><dd><code>{targetEntity.trim()}</code>{#if expectVersion.trim()}, expect <code>{expectVersion.trim()}</code> after{/if}</dd>
          <dt>Installed</dt><dd>{#if installedVersion}<code>{installedVersion}</code>{:else}unknown{/if}</dd>
          {#if pkgInfo}
            <dt>Size</dt><dd>{formatBytes(pkgInfo.size)} ({pkgInfo.size.toLocaleString()} bytes)</dd>
            <dt>SHA-256</dt><dd><code class="hash">{pkgInfo.sha256}</code></dd>
            {#if pkgInfo.hex}
              <dt>Intel HEX</dt><dd>valid, {pkgInfo.hex.records} records, {hexSpan(pkgInfo.hex)}</dd>
            {/if}
          {:else if !pkgError}
            <dt>Package</dt><dd>checking…</dd>
          {/if}
          <dt>Upload to</dt><dd><code>{uploadPath}</code></dd>
          <dt>Updates on</dt><dd><code>{updatesPath}</code>, {mode === "automated" ? "automated" : "prepare, then execute"}</dd>
          {#if fileSignature.trim()}<dt>Signature</dt><dd><code class="hash">{fileSignature.trim()}</code></dd>{/if}
        </dl>
        {#if pkgError}<p class="error-text">{pkgError}</p>{/if}
        {#if pkgInfo?.hexError && (prefs.value?.flash.validateHex ?? true)}
          <p class="error-text">Not valid Intel HEX: {pkgInfo.hexError}</p>
        {/if}
        <div class="actions">
          <button onclick={() => (confirming = false)}>Cancel</button>
          <button class="primary" onclick={start}
            disabled={!!pkgError || (!!pkgInfo?.hexError && (prefs.value?.flash.validateHex ?? true))}>Flash now</button>
        </div>
      </div>
    {/if}

    {#if !confirming}
    <div class="actions">
      {#if startError}<span class="error-text">{startError}</span>{/if}
      {#if running}
        {#if current?.stage === "executing"}
          <button class="secondary" onclick={cancel} disabled={cancelling}
            title="The ECU keeps flashing; the app only stops following it">
            {cancelling ? "Stopping…" : "Stop watching"}
          </button>
        {:else}
          <button class="secondary" onclick={cancel} disabled={cancelling}>
            {cancelling ? "Stopping…" : "Cancel"}
          </button>
        {/if}
      {:else}
        <button class="primary" onclick={requestStart} disabled={!canStart}>Start flashing</button>
      {/if}
    </div>
    {/if}
  </div>

  <Batch draft={{ package: packagePath, target: targetEntity, mode }} onPackage={(p) => { if (!running) packagePath = p; }} />
 </div>

 <div class="run">
  {#if !current}
    <div class="card night progress idle">
      <ol class="stepper">
        {#each steps as step, i}
          <li class="todo"><span class="dot">{i + 1}</span><span class="step-label">{step.label}</span></li>
        {/each}
      </ol>
      <div class="bar-head">
        <span class="status-text">Ready to flash</span>
        <span class="pct">0%</span>
      </div>
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><div class="fill" style:width="0%"></div></div>
      <div class="meta">&nbsp;</div>
      <div class="idle-hint">
        <p>Choose a package and a target ECU, then start flashing.</p>
        <p class="muted">Upload, prepare and flash progress, the software version before and after, and the
          verbose activity log show up here while the ECU is reprogrammed.</p>
      </div>
    </div>
  {:else}
    <div class="card night progress" data-stage={current.stage}>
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

      {#if verifyProblem}
        <div class="banner failed">Flashed, but {verifyProblem}</div>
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

      <div class="log">
        <div class="log-head">
          Activity ({shownLog.length})
          <span class="log-tools">
            <label class="toggle"><input type="checkbox" bind:checked={showDetails} /> Details</label>
            <button class="mini" onclick={copyLog} disabled={log.length === 0}>{copied ? "Copied" : "Copy"}</button>
          </span>
        </div>
        <ul bind:this={logEl}>
          {#each shownLog as entry}
            <li class={entry.stage} class:detail={entry.detail}>
              <span class="tick"></span><span class="text">{entry.text}</span>
              <time title={entry.at}>{entry.elapsed}</time>
            </li>
          {/each}
        </ul>
        {#if logFile}
          <div class="log-file">
            <span title={logFile}>Profiled to <span class="mono">{logFile.split(/[\\/]/).pop()}</span></span>
            <button class="mini" onclick={() => api.revealLogFile()}>Show in folder</button>
          </div>
        {/if}
      </div>

      {#if !running}
        <div class="actions"><button class="secondary" onclick={reset}>Done</button></div>
      {/if}
    </div>
  {/if}
 </div>
 </div>
</section>

<style>
  .flash {
    --c-fg: var(--text);
    --c-muted: var(--text-muted);
    --c-accent: var(--accent);
    --c-ok: var(--ok);
    --c-bad: var(--danger);
    --c-soft: var(--surface-2);
    color: var(--c-fg);
    container-type: inline-size;
    height: 100%;
  }
  .panes, .setup, .run { display: flex; flex-direction: column; gap: 12px; min-width: 0; }
  /* Wide: setup and batch on the left, the run with its log fills the right. */
  @container (min-width: 720px) {
    .panes {
      height: 100%;
      display: grid; grid-template-columns: minmax(320px, 1fr) minmax(0, 1.15fr); gap: 12px;
    }
    .setup { min-height: 0; overflow: auto; }
    .run { min-height: 0; }
    .run > .progress { flex: 1; min-height: 0; }
    .run .log { flex: 1; min-height: 0; display: flex; flex-direction: column; }
    .run .log ul { flex: 1; max-height: none; }
  }
  .idle-hint { margin-top: 8px; padding: 16px; border-radius: 14px; border: 1.5px dashed var(--border); font-size: 13px; }
  .idle-hint p { margin: 0 0 6px; }
  .idle-hint p:last-child { margin: 0; font-size: 12.5px; }

  .card { display: flex; flex-direction: column; gap: 16px; padding: 18px 20px; }
  .confirm { display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; border-radius: 14px;
    background: color-mix(in srgb, var(--accent) 12%, transparent); border: 1px solid color-mix(in srgb, var(--accent) 35%, transparent); }
  .confirm p { margin: 0; font-size: 13px; }
  .run-summary { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 13px; margin-top: -6px; }
  .run-summary .mono { font-weight: 600; }
  /* The night card swaps the palette; re-read it here. */
  .progress { gap: 16px; --c-fg: var(--text); --c-muted: var(--text-muted); --c-soft: var(--surface-2); }
  .progress > * { position: relative; z-index: 1; }
  .row { display: flex; gap: 16px; flex-wrap: wrap; align-items: flex-end; }
  .row > .field { flex: 1 1 100%; }
  .grow { flex: 1 1 180px; }
  .field { display: flex; flex-direction: column; gap: 6px; }
  .label { font-size: 12.5px; font-weight: 500; color: var(--c-muted); }

  input, select { height: 40px; }
  select { padding: 0 10px; }

  .file {
    display: grid; grid-template-columns: 1fr auto; grid-template-rows: auto auto; column-gap: 12px;
    align-items: center; padding: 14px 16px; border-radius: 14px;
    border: 1.5px dashed color-mix(in srgb, var(--c-accent) 35%, transparent);
    background: var(--c-soft);
  }
  .file button { grid-row: 1 / span 2; grid-column: 2; }
  .file-name { font-weight: 600; font-size: 14px; }
  .file-path { font-size: 12px; color: var(--c-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .file-hint { color: var(--c-muted); font-size: 14px; grid-row: 1 / span 2; }

  .actions button, .file button { height: 40px; padding: 0 20px; }

  .segmented {
    display: flex; padding: 3px; border-radius: 999px;
    background: var(--c-soft); border: 1px solid var(--glass-border);
  }
  .segmented button {
    flex: 1; white-space: nowrap; border: 0; height: 32px; padding: 0 14px; background: transparent; box-shadow: none;
    color: var(--c-muted); border-radius: 999px;
  }
  .segmented button:hover:not(:disabled) { background: transparent; box-shadow: none; color: var(--c-fg); }
  .segmented button.on, .segmented button.on:hover:not(:disabled) {
    background: var(--glass-strong); color: var(--c-fg); font-weight: 600;
    box-shadow: 0 2px 8px -2px rgb(60 40 20 / 0.2);
  }

  .disclosure {
    align-self: flex-start; background: none; border: 0; padding: 0; box-shadow: none;
    color: var(--c-muted); font-size: 13px;
  }
  .disclosure:hover:not(:disabled) { background: none; box-shadow: none; color: var(--c-fg); }
  .chev { display: inline-block; transition: transform 0.15s; }
  .chev.open { transform: rotate(90deg); }
  .advanced { padding-top: 2px; }

  .actions { display: flex; justify-content: flex-end; align-items: center; gap: 12px; }
  .error-text { color: var(--c-bad); font-size: 13px; margin-right: auto; }

  /* Stepper */
  .stepper { list-style: none; display: flex; margin: 0; padding: 0; }
  .stepper li {
    flex: 1; display: flex; flex-direction: column; align-items: center; gap: 8px;
    position: relative; font-size: 12px; color: var(--c-muted);
  }
  .stepper li + li::before {
    content: ""; position: absolute; top: 13px; right: calc(50% + 18px); width: calc(100% - 36px);
    height: 2px; border-radius: 2px; background: var(--border);
  }
  .stepper li.done + li::before { background: var(--accent-grad); }
  .dot {
    position: relative; z-index: 1; width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center;
    background: rgb(255 255 255 / 0.06); border: 1.5px solid var(--border); font-weight: 600; font-size: 12px;
  }
  .done .dot { background: var(--accent-grad); border-color: transparent; color: #fff; }
  .active .dot { border-color: var(--c-accent); color: var(--accent-2); box-shadow: 0 0 0 4px var(--accent-soft); }
  .active { color: var(--c-fg); font-weight: 600; }
  .failed .dot { background: var(--c-bad); border-color: var(--c-bad); color: #fff; }

  /* Overall progress */
  .bar-head { display: flex; justify-content: space-between; align-items: baseline; }
  .status-text { font-weight: 600; font-size: 15px; }
  .pct { font-variant-numeric: tabular-nums; font-size: 26px; font-weight: 650; letter-spacing: -0.02em; }
  .bar { height: 10px; border-radius: 999px; background: rgb(255 255 255 / 0.08); overflow: hidden; margin-top: -8px; }
  .fill {
    height: 100%; background: var(--accent-grad); border-radius: inherit;
    transition: width 0.3s ease; position: relative; overflow: hidden;
    box-shadow: 0 0 12px -2px var(--c-accent);
  }
  [data-stage="completed"] .fill { background: var(--c-ok); box-shadow: 0 0 12px -2px var(--c-ok); }
  [data-stage="failed"] .fill, [data-stage="cancelled"] .fill { background: var(--c-bad); box-shadow: none; }
  .fill.indeterminate::after {
    content: ""; position: absolute; inset: 0;
    background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.45), transparent);
    animation: shimmer 1.4s infinite;
  }
  @keyframes shimmer { from { transform: translateX(-100%); } to { transform: translateX(100%); } }
  .meta { font-size: 12px; color: var(--c-muted); min-height: 16px; margin-top: -8px; }
  code { font-family: var(--mono); font-size: 12px; background: var(--c-soft); padding: 1px 6px; border-radius: 6px; }

  .banner { padding: 10px 14px; border-radius: 12px; font-size: 13px; }
  .banner.failed { background: color-mix(in srgb, var(--c-bad) 18%, transparent); color: #ff9d94; }
  .banner.cancelled { background: var(--c-soft); color: var(--c-muted); }

  .hint { font-size: 12px; color: var(--c-muted); min-height: 18px; margin-top: -2px; }
  .versions {
    display: flex; align-items: center; gap: 10px; flex-wrap: wrap; font-size: 13px;
    padding: 10px 14px; border-radius: 12px; background: var(--c-soft);
  }
  .versions.changed { background: color-mix(in srgb, var(--c-ok) 16%, transparent); }
  .ver-label { color: var(--c-muted); margin-right: 4px; }
  .versions code { background: rgb(255 255 255 / 0.08); }
  .versions code.old { color: var(--c-muted); text-decoration: line-through; }
  .versions code.new { color: #6fd6a0; font-weight: 600; }
  .arrow { color: var(--c-muted); }
  .ver-note { color: var(--c-muted); font-size: 12px; }

  .entities { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .entities li { display: grid; grid-template-columns: 90px 1fr 70px; align-items: center; gap: 12px; font-size: 13px; }
  .ent-name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; }
  .ent-status { text-align: right; color: var(--c-muted); font-variant-numeric: tabular-nums; }
  .mini-bar { height: 6px; background: rgb(255 255 255 / 0.08); border-radius: 999px; overflow: hidden; }
  .mini-bar div { height: 100%; background: var(--accent-grad); transition: width 0.3s; }
  .mini-bar.complete div { background: var(--c-ok); }
  .mini-bar.failed div { background: var(--c-bad); }

  /* Activity, drawn as a timeline */
  .log ul { list-style: none; margin: 10px 0 0; padding: 0 0 0 4px; max-height: 420px; overflow: auto; font-size: 12.5px; }
  .log li { display: grid; grid-template-columns: 14px 1fr auto; gap: 10px; align-items: start; padding: 0 0 10px; position: relative; }
  .log li:not(:last-child)::before {
    content: ""; position: absolute; left: 4px; top: 12px; bottom: -2px; width: 1px; background: var(--border);
  }
  .tick { width: 9px; height: 9px; margin-top: 5px; border-radius: 50%; background: var(--c-fg); opacity: 0.85; }
  .log li.completed .tick { background: var(--c-ok); opacity: 1; }
  .log li.failed .tick { background: var(--c-bad); opacity: 1; }
  .log li:not(:last-child) .tick { opacity: 0.45; }
  .log time { color: var(--c-muted); font-variant-numeric: tabular-nums; font-family: var(--mono); font-size: 11px; }
  .log-head { display: flex; align-items: center; gap: 8px; font-size: 13px; color: var(--c-muted); }
  .log-tools { margin-left: auto; display: flex; align-items: center; gap: 10px; }
  .toggle { display: flex; align-items: center; gap: 5px; font-size: 12px; cursor: pointer; }
  .toggle input { width: auto; height: auto; margin: 0; accent-color: var(--c-accent); }
  .log-file { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 11.5px; color: var(--c-muted); margin-top: 6px; }
  .mini { height: 24px; padding: 0 10px; font-size: 11.5px; }
  .log li.detail .text { font-family: var(--mono); font-size: 11px; color: var(--c-muted); word-break: break-all; }
  .log li.detail .tick { width: 5px; height: 5px; margin: 7px 2px 0; opacity: 0.35; }
  .facts { display: grid; grid-template-columns: max-content 1fr; gap: 3px 12px; margin: 0; font-size: 12px; }
  .facts dt { color: var(--c-muted); }
  .facts dd { margin: 0; min-width: 0; }
  .facts .hash { word-break: break-all; font-size: 11px; }
</style>
