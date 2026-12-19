<script lang="ts">
  // Middle column: everything about the selected entity (component, app or
  // area) on one page: what it offers, related entities, data and faults.
  import {
    api, errorText, refFromHref, valueText,
    type Component, type DataMeta, type EntityDetails, type Fault, type FaultDetail,
  } from "../lib/api";
  import type { EntityKind, EntityRef } from "../lib/flash";
  import { refreshSummary, select, selectedRef, vehicle } from "../lib/connection.svelte";
  import { prefs } from "../lib/settings.svelte";
  import Operations from "./Operations.svelte";
  import BulkData from "./BulkData.svelte";
  import DiffCard from "./DiffCard.svelte";
  import type { SnapshotDiff } from "../lib/api";

  // Resource collections as the server names them in an entity's body.
  const COLLECTIONS = [
    "data", "faults", "bulk-data", "updates", "operations", "configurations",
    "modes", "locks", "logs", "subcomponents", "hosts", "contains", "data-lists",
  ];
  // Child collections listed under "Related" (`fft-sovd children`).
  const CHILDREN = ["hosts", "contains", "subcomponents"] as const;
  // Links to a single related entity.
  const LINKS: Record<string, string> = { "is-located-on": "Runs on", "belongs-to": "Belongs to" };
  const PLURAL: Record<EntityKind, string> = { component: "components", app: "apps", area: "areas", function: "functions" };

  interface Related { label: string; ref: EntityRef; name: string }

  let details = $state<EntityDetails | null>(null);
  let data = $state<DataMeta[]>([]);
  let values = $state<Record<string, { text: string; error?: string }>>({});
  let faults = $state<Fault[] | null>(null);
  let openFault = $state<string | null>(null);
  let faultDetail = $state<Record<string, FaultDetail | string>>({});
  let loading = $state(false);
  let error = $state<string | null>(null);
  let readAt = $state<string | null>(null);
  let related = $state<Related[]>([]);

  const kind = $derived(vehicle.selectedKind);
  const summary = $derived(kind === "component" ? vehicle.components.find((c) => c.id === vehicle.selected) : undefined);
  const offers = $derived(details ? COLLECTIONS.filter((k) => typeof details?.[k] === "string") : []);
  const hasData = $derived(offers.includes("data"));
  const hasFaults = $derived(offers.includes("faults"));
  const hasOperations = $derived(offers.includes("operations"));
  const hasBulkData = $derived(offers.includes("bulk-data"));
  const groups = $derived.by(() => {
    const by = new Map<string, DataMeta[]>();
    for (const d of data) by.set(d.category, [...(by.get(d.category) ?? []), d]);
    return [...by.entries()];
  });

  // Reload whenever the selection changes.
  $effect(() => {
    const ref = selectedRef();
    void vehicle.revision;
    if (ref) load(ref);
  });

  const current = (ref: EntityRef) => vehicle.selected === ref.id && vehicle.selectedKind === ref.kind;

  function nameOf(ref: EntityRef): string {
    const pool: Component[] = ref.kind === "component" ? vehicle.components : ref.kind === "app" ? vehicle.apps : ref.kind === "area" ? vehicle.areas : [];
    return pool.find((c) => c.id === ref.id)?.name ?? ref.id;
  }

  async function loadRelated(ref: EntityRef, d: EntityDetails): Promise<Related[]> {
    const out: Related[] = [];
    for (const [key, label] of Object.entries(LINKS)) {
      const r = refFromHref(d[key] as string | undefined);
      if (r) out.push({ label, ref: r, name: nameOf(r) });
    }
    const lists = await Promise.all(
      CHILDREN.filter((rel) => typeof d[rel] === "string").map(async (rel) => {
        const items = await api.listChildren(ref, rel).catch(() => [] as Component[]);
        const label = rel === "hosts" ? "Hosts" : rel === "contains" ? "Contains" : "Subcomponent";
        return items.flatMap((c) => {
          const r = refFromHref(c.href) ?? { kind: rel === "subcomponents" ? "component" : "app", id: c.id } as EntityRef;
          return [{ label, ref: r, name: c.name || c.id }];
        });
      }),
    );
    return [...out, ...lists.flat()];
  }

  async function load(ref: EntityRef) {
    loading = true;
    error = null;
    details = null;
    data = [];
    values = {};
    faults = null;
    openFault = null;
    faultDetail = {};
    related = [];
    readAt = null;
    clearMsg = null;
    confirmClear = false;
    try {
      const d = await api.entityDetails(ref);
      if (!current(ref)) return;
      details = d;
      const [list, f, rel] = await Promise.all([
        typeof d.data === "string" ? api.listData(ref).catch(() => [] as DataMeta[]) : Promise.resolve([] as DataMeta[]),
        typeof d.faults === "string" ? api.listFaults(ref).catch(() => null) : Promise.resolve(null),
        loadRelated(ref, d),
      ]);
      if (!current(ref)) return;
      data = list;
      faults = f;
      related = rel;
      if (prefs.value?.appearance.autoReadValues ?? true) await readValues(ref);
    } catch (e) {
      if (current(ref)) error = errorText(e);
    } finally {
      if (current(ref)) loading = false;
    }
  }

  // One call reads every value (`fft-sovd data values`).
  async function readValues(ent: EntityRef, isLive = false) {
    let rows;
    try {
      rows = await api.readValues(ent, isLive);
    } catch (e) {
      if (current(ent) && !isLive) error = errorText(e);
      return;
    }
    if (!current(ent)) return;
    if (!isLive) data = rows.map(({ value: _v, error: _e, ...meta }) => meta);
    values = Object.fromEntries(rows.map((r) => [r.id, r.error ? { text: "", error: r.error } : { text: valueText(r.value) }]));
    readAt = new Date().toLocaleTimeString();
  }

  // Live: re-read every value every LIVE_MS (`fft-sovd data values --watch`).
  const LIVE_MS = 2000;
  let live = $state(false);
  $effect(() => {
    const ref = selectedRef();
    if (!live || !ref || !hasData) return;
    let busy = false;
    const timer = setInterval(async () => {
      if (busy) return;
      busy = true;
      await readValues(ref, true);
      busy = false;
    }, LIVE_MS);
    return () => clearInterval(timer);
  });

  let exported = $state<string | null>(null);
  async function exportSnapshot() {
    const ref = selectedRef();
    if (!ref) return;
    const id = ref.id;
    const { save } = await import("@tauri-apps/plugin-dialog");
    const stamp = new Date().toISOString().slice(0, 19).replace(/[-:]/g, "");
    const path = await save({
      title: `Export ${ref.kind} snapshot`,
      defaultPath: `${id}-${stamp}Z.json`,
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!path) return;
    try {
      exported = await api.saveSnapshot(ref, path);
      setTimeout(() => (exported = null), 4000);
    } catch (e) {
      error = errorText(e);
    }
  }

  // Compare with a saved snapshot (fft-sovd diff FILE).
  let comparison = $state<{ diff: SnapshotDiff; file: string; of: string } | null>(null);
  let comparing = $state(false);
  async function compareSnapshot() {
    const ref = selectedRef();
    if (!ref) return;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({
      title: "Compare with a snapshot",
      multiple: false,
      directory: false,
      filters: [{ name: "Snapshot", extensions: ["json"] }],
    });
    if (typeof path !== "string") return;
    comparing = true;
    try {
      const diff = await api.compareSnapshot(ref, path);
      comparison = { diff, file: path, of: vehicle.selected ?? "" };
    } catch (e) {
      error = errorText(e);
    } finally {
      comparing = false;
    }
  }

  async function toggleFault(code: string) {
    openFault = openFault === code ? null : code;
    const ref = selectedRef();
    if (!openFault || faultDetail[code] || !ref) return;
    try {
      faultDetail[code] = await api.getFault(ref, code);
    } catch (e) {
      faultDetail[code] = errorText(e);
    }
  }

  // Clearing faults (`fft-sovd faults clear`). "all" asks first.
  let confirmClear = $state(false);
  let clearing = $state(false);
  let clearMsg = $state<{ ok: boolean; text: string } | null>(null);
  async function clearFaults(codes: string[]) {
    const ref = selectedRef();
    if (!ref) return;
    clearing = true;
    clearMsg = null;
    try {
      const done = await api.clearFaults(ref, codes);
      if (!current(ref)) return;
      clearMsg = { ok: true, text: done.length ? `Cleared ${done.join(", ")}.` : "No faults to clear." };
      faults = await api.listFaults(ref).catch(() => faults);
      openFault = null;
      if (ref.kind === "component") refreshSummary(ref.id);
    } catch (e) {
      if (current(ref)) clearMsg = { ok: false, text: errorText(e) };
    } finally {
      clearing = false;
      confirmClear = false;
    }
  }

  function faultState(f: Fault): string | null {
    const s = f.status as Record<string, unknown> | undefined;
    if (!s) return null;
    const v = s.state ?? s.aggregatedStatus ?? s.testFailed;
    return v === undefined ? null : String(v);
  }
</script>

{#if !vehicle.selected}
  <div class="card muted">Select a component, app or area on the left.</div>
{:else}
  <div class="stack">
    <div class="card header">
      <div class="title">
        <div>
          <h1>{details?.name ?? summary?.name ?? vehicle.selected}</h1>
          <p class="mono muted">{PLURAL[kind]}/{vehicle.selected}</p>
        </div>
        <div class="head-actions">
          <button onclick={compareSnapshot} disabled={loading || comparing || !details} title="What changed since a saved snapshot, e.g. before flashing (fft-sovd diff FILE)">
            {comparing ? "Comparing…" : "Compare…"}
          </button>
          <button onclick={exportSnapshot} disabled={loading || !details} title="Save offers, software version, all data values and faults as JSON (fft-sovd snapshot)">
            {exported ? "Saved" : "Export"}
          </button>
          <button onclick={() => { const r = selectedRef(); if (r) load(r); }} disabled={loading}>
            {loading ? "Reading…" : "Refresh"}
          </button>
        </div>
      </div>
      <div class="facts">
        {#if kind === "component"}
          <div><span class="k">Software</span><span class="v mono">{summary?.version ?? "unknown"}</span></div>
        {/if}
        {#if hasData}<div><span class="k">Data</span><span class="v">{data.length}</span></div>{/if}
        {#if hasFaults}<div><span class="k">Faults</span><span class="v" class:bad={!!faults?.length}>{faults?.length ?? "–"}</span></div>{/if}
        {#each Object.entries(details?.variant ?? {}) as [k, v]}
          <div><span class="k">{k}</span><span class="v mono">{valueText(v)}</span></div>
        {/each}
      </div>
      {#if offers.length}
        <div class="offers">
          {#each offers as o}<span class="tag">{o}</span>{/each}
        </div>
      {/if}
      {#if related.length}
        <div class="related">
          {#each related as r (r.label + r.ref.kind + r.ref.id)}
            <button class="rel" onclick={() => select(r.ref)} title="Open {PLURAL[r.ref.kind]}/{r.ref.id}">
              <span class="rk">{r.label}</span>
              <span class="rn">{r.name}</span>
              <span class="rt">{r.ref.kind}</span>
            </button>
          {/each}
        </div>
      {/if}
      {#if error}<p class="error">{error}</p>{/if}
    </div>

    {#if comparison && comparison.of === vehicle.selected}
      <DiffCard diff={comparison.diff} file={comparison.file} onclose={() => (comparison = null)} />
    {/if}

    {#if hasData || loading}
    <div class="card">
      <div class="section-head">
        <h2>Data</h2>
        <span class="muted small">
          {readAt ? `read at ${readAt}` : ""}
          {#if data.length}
            <label class="live" title="Re-read every value every 2 s (fft-sovd data values --watch)">
              <input type="checkbox" bind:checked={live} /> Live
            </label>
            <button class="mini" onclick={() => { const r = selectedRef(); if (r) readValues(r); }}>{readAt ? "Read again" : "Read values"}</button>
          {/if}
        </span>
      </div>
      {#if data.length === 0}
        <p class="muted small">{loading ? "Loading…" : "No data resources."}</p>
      {:else}
        <table>
          <tbody>
            {#each groups as [category, items]}
              <tr class="cat"><th colspan="2">{category}</th></tr>
              {#each items as d (d.id)}
                <tr>
                  <td class="name"><span>{d.name}</span><span class="mono muted">{d.id}</span></td>
                  <td class="value mono" class:err={!!values[d.id]?.error} title={values[d.id]?.error ?? values[d.id]?.text}>
                    {values[d.id]?.error ? "read failed" : (values[d.id]?.text ?? (readAt || loading ? "…" : "–"))}
                  </td>
                </tr>
              {/each}
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
    {/if}

    {#if hasOperations && details}
      {@const ref = selectedRef()}
      {#if ref}<Operations entity={ref} />{/if}
    {/if}

    {#if hasBulkData && details}
      {@const ref = selectedRef()}
      {#if ref}<BulkData entity={ref} />{/if}
    {/if}

    {#if hasFaults || loading}
    <div class="card">
      <div class="section-head">
        <h2>Faults</h2>
        {#if faults?.length}
          <span class="small">
            {#if confirmClear}
              <span class="muted">Clear {faults.length} fault{faults.length === 1 ? "" : "s"}?</span>
              <button class="mini danger" onclick={() => clearFaults([])} disabled={clearing}>{clearing ? "Clearing…" : "Clear"}</button>
              <button class="mini" onclick={() => (confirmClear = false)} disabled={clearing}>Cancel</button>
            {:else}
              <button class="mini" onclick={() => (confirmClear = true)} title="Delete every fault on the ECU (fft-sovd faults clear --all)">Clear all</button>
            {/if}
          </span>
        {/if}
      </div>
      {#if clearMsg}<p class="small" class:ok={clearMsg.ok} class:error={!clearMsg.ok}>{clearMsg.text}</p>{/if}
      {#if faults === null}
        <p class="muted small">{loading ? "Loading…" : "Faults could not be read."}</p>
      {:else if faults.length === 0}
        <p class="ok small">No faults stored.</p>
      {:else}
        <ul class="faults">
          {#each faults as f (f.code)}
            <li>
              <button class="fault" onclick={() => toggleFault(f.code)} aria-expanded={openFault === f.code}>
                <span class="code mono">{f.display_code ?? f.code}</span>
                <span class="fname">{f.fault_name}</span>
                {#if faultState(f)}<span class="tag">{faultState(f)}</span>{/if}
                {#if f.severity !== undefined}<span class="sev s{Math.min(f.severity, 4)}">severity {f.severity}</span>{/if}
              </button>
              {#if openFault === f.code}
                {@const fd = faultDetail[f.code]}
                <div class="fault-detail">
                  {#if fd === undefined}<span class="muted">Loading…</span>
                  {:else if typeof fd === "string"}<span class="error">{fd}</span>
                  {:else}
                    {#if fd.item.symptom}<p>{fd.item.symptom}</p>{/if}
                    {#if fd.item.status}<pre class="mono">{JSON.stringify(fd.item.status, null, 2)}</pre>{/if}
                    {#if fd.environment_data}
                      <div class="muted small">Environment data</div>
                      <pre class="mono">{JSON.stringify(fd.environment_data, null, 2)}</pre>
                    {/if}
                  {/if}
                  <button class="mini clear-one" onclick={() => clearFaults([f.code])} disabled={clearing} title="fft-sovd faults clear ENTITY {f.code}">Clear this fault</button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
    {/if}
  </div>
{/if}

<style>
  .stack { display: flex; flex-direction: column; gap: 10px; }
  /* Lives in the narrow right-hand column, so everything is packed tight. */
  .card { padding: 14px 16px; }
  .card h2 { font-size: 15px; }
  .title { display: flex; flex-direction: column; gap: 10px; }
  .title h1 { font-size: 18px; }
  .title p { margin: 2px 0 0; font-size: 12px; }
  .head-actions { display: flex; gap: 6px; }
  .head-actions button { flex: 1; height: 30px; padding: 0 10px; font-size: 12.5px; }
  .facts { display: flex; flex-wrap: wrap; gap: 6px 20px; margin-top: 12px; }
  .facts > div { display: flex; flex-direction: column; }
  .k { font-size: 11px; color: var(--text-muted); }
  .v { font-weight: 600; font-size: 14px; }
  .v.bad { color: var(--danger); }
  .offers { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 10px; }
  .tag {
    font-size: 11px; padding: 2px 8px; border-radius: 999px;
    background: var(--surface-2); border: 1px solid var(--glass-border); color: var(--text-muted);
  }
  .related { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 12px; }
  .rel {
    height: auto; display: flex; align-items: center; gap: 6px; padding: 4px 10px 4px 8px;
    border-radius: 999px; font-size: 12px; background: var(--surface-2); box-shadow: none;
  }
  .rel .rk { color: var(--text-muted); font-size: 11px; }
  .rel .rn { font-weight: 600; }
  .rel .rt { font-size: 10.5px; color: var(--accent); }
  .section-head { display: flex; justify-content: space-between; align-items: baseline; flex-wrap: wrap; gap: 4px 8px; margin-bottom: 6px; }
  .small { font-size: 12.5px; margin: 0; }
  .live { display: inline-flex; align-items: center; gap: 4px; margin-left: 8px; font-size: 11.5px; cursor: pointer; }
  .live input { width: 13px; height: 13px; margin: 0; accent-color: var(--accent); }
  .mini { height: 24px; padding: 0 10px; font-size: 11.5px; margin-left: 8px; }
  .ok { color: var(--ok); }
  .section-head + .small { margin: -2px 0 8px; }
  .mini.danger { background: var(--danger); color: #fff; border-color: transparent; }
  .clear-one { margin: 2px 0 6px; }
  .mini.clear-one { margin-left: 0; }

  table { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  tr.cat th {
    text-align: left; font-size: 11px; font-weight: 600; color: var(--accent);
    text-transform: none; padding: 10px 0 3px;
  }
  tr.cat:first-child th { padding-top: 0; }
  td { padding: 4px 0; border-top: 1px solid var(--border); vertical-align: top; }
  td.name { width: 58%; padding-right: 10px; }
  td.name span { display: block; }
  td.name .mono { font-size: 11px; }
  td.value { text-align: right; word-break: break-all; font-size: 12px; }
  td.value.err { color: var(--danger); }

  .faults { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .fault {
    width: 100%; display: flex; align-items: center; flex-wrap: wrap; gap: 4px 8px; text-align: left; height: auto;
    border-radius: 12px; padding: 6px 10px; background: var(--surface-2); box-shadow: none;
  }
  .code { font-weight: 600; font-size: 12.5px; }
  .fname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sev { font-size: 11px; padding: 2px 8px; border-radius: 999px; background: var(--surface-2); }
  .sev.s0, .sev.s1 { background: color-mix(in srgb, var(--danger) 18%, transparent); color: var(--danger); }
  .sev.s2 { background: color-mix(in srgb, var(--warn) 20%, transparent); color: var(--warn); }
  .fault-detail { padding: 8px 12px 4px; font-size: 12.5px; }
  .fault-detail p { margin: 0 0 6px; }
  pre {
    margin: 4px 0 8px; padding: 10px; overflow: auto; font-size: 11.5px;
    background: var(--surface-2); border: 1px solid var(--glass-border); border-radius: var(--radius-sm);
  }
</style>
