<script lang="ts">
  // Middle column: everything about the selected component on one page:
  // what it offers, all data values and all faults.
  import {
    api, component, errorText, valueText,
    type DataMeta, type EntityDetails, type Fault, type FaultDetail,
  } from "../lib/api";
  import { vehicle } from "../lib/connection.svelte";
  import { prefs } from "../lib/settings.svelte";

  const COLLECTIONS = [
    "data", "faults", "bulk_data", "updates", "operations", "configurations",
    "modes", "locks", "logs", "subcomponents", "hosts", "data_lists",
  ];

  let details = $state<EntityDetails | null>(null);
  let data = $state<DataMeta[]>([]);
  let values = $state<Record<string, { text: string; error?: string }>>({});
  let faults = $state<Fault[] | null>(null);
  let openFault = $state<string | null>(null);
  let faultDetail = $state<Record<string, FaultDetail | string>>({});
  let loading = $state(false);
  let error = $state<string | null>(null);
  let readAt = $state<string | null>(null);

  const summary = $derived(vehicle.components.find((c) => c.id === vehicle.selected));
  const offers = $derived(details ? COLLECTIONS.filter((k) => typeof details?.[k] === "string") : []);
  const groups = $derived.by(() => {
    const by = new Map<string, DataMeta[]>();
    for (const d of data) by.set(d.category, [...(by.get(d.category) ?? []), d]);
    return [...by.entries()];
  });

  // Reload whenever the selection changes.
  $effect(() => {
    const id = vehicle.selected;
    void vehicle.revision;
    if (id) load(id);
  });

  async function load(id: string) {
    loading = true;
    error = null;
    details = null;
    data = [];
    values = {};
    faults = null;
    openFault = null;
    faultDetail = {};
    const ent = component(id);
    try {
      const [d, list, f] = await Promise.all([
        api.entityDetails(ent),
        api.listData(ent).catch(() => [] as DataMeta[]),
        api.listFaults(ent).catch(() => null),
      ]);
      if (vehicle.selected !== id) return;
      details = d;
      data = list;
      faults = f;
      if (prefs.value?.appearance.autoReadValues ?? true) await readValues(id);
    } catch (e) {
      if (vehicle.selected === id) error = errorText(e);
    } finally {
      if (vehicle.selected === id) loading = false;
    }
  }

  async function readValues(id: string) {
    const ent = component(id);
    const results = await Promise.all(
      data.map(async (d) => {
        try {
          const v = await api.readData(ent, d.id);
          return [d.id, { text: valueText(v.data) }] as const;
        } catch (e) {
          return [d.id, { text: "", error: errorText(e) }] as const;
        }
      }),
    );
    if (vehicle.selected !== id) return;
    values = Object.fromEntries(results);
    readAt = new Date().toLocaleTimeString();
  }

  let exported = $state<string | null>(null);
  async function exportSnapshot() {
    const id = vehicle.selected;
    if (!id) return;
    const { save } = await import("@tauri-apps/plugin-dialog");
    const stamp = new Date().toISOString().slice(0, 19).replace(/[-:]/g, "");
    const path = await save({
      title: "Export component snapshot",
      defaultPath: `${id}-${stamp}Z.json`,
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!path) return;
    try {
      exported = await api.saveSnapshot(component(id), path);
      setTimeout(() => (exported = null), 4000);
    } catch (e) {
      error = errorText(e);
    }
  }

  async function toggleFault(code: string) {
    openFault = openFault === code ? null : code;
    if (!openFault || faultDetail[code] || !vehicle.selected) return;
    try {
      faultDetail[code] = await api.getFault(component(vehicle.selected), code);
    } catch (e) {
      faultDetail[code] = errorText(e);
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
  <div class="card muted">Select a component on the left.</div>
{:else}
  <div class="stack">
    <div class="card header">
      <div class="title">
        <div>
          <h1>{details?.name ?? summary?.name ?? vehicle.selected}</h1>
          <p class="mono muted">components/{vehicle.selected}</p>
        </div>
        <div class="head-actions">
          <button onclick={exportSnapshot} disabled={loading || !details} title="Save offers, software version, all data values and faults as JSON (fft-sovd snapshot)">
            {exported ? "Saved" : "Export"}
          </button>
          <button onclick={() => vehicle.selected && load(vehicle.selected)} disabled={loading}>
            {loading ? "Reading…" : "Refresh"}
          </button>
        </div>
      </div>
      <div class="facts">
        <div><span class="k">Software</span><span class="v mono">{summary?.version ?? "unknown"}</span></div>
        <div><span class="k">Data</span><span class="v">{data.length}</span></div>
        <div><span class="k">Faults</span><span class="v" class:bad={!!faults?.length}>{faults?.length ?? "–"}</span></div>
        {#each Object.entries(details?.variant ?? {}) as [k, v]}
          <div><span class="k">{k}</span><span class="v mono">{valueText(v)}</span></div>
        {/each}
      </div>
      {#if offers.length}
        <div class="offers">
          {#each offers as o}<span class="tag">{o.replace("_", "-")}</span>{/each}
        </div>
      {/if}
      {#if error}<p class="error">{error}</p>{/if}
    </div>

    <div class="card">
      <div class="section-head">
        <h2>Data</h2>
        <span class="muted small">
          {readAt ? `read at ${readAt}` : ""}
          {#if data.length}
            <button class="mini" onclick={() => vehicle.selected && readValues(vehicle.selected)}>{readAt ? "Read again" : "Read values"}</button>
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

    <div class="card">
      <div class="section-head"><h2>Faults</h2></div>
      {#if faults === null}
        <p class="muted small">{loading ? "Loading…" : "This component has no faults resource."}</p>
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
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
{/if}

<style>
  .stack { display: flex; flex-direction: column; gap: 12px; }
  .card { padding: 18px 20px; }
  .title { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; }
  .title h1 { font-size: 22px; }
  .title p { margin: 2px 0 0; }
  .head-actions { display: flex; gap: 8px; }
  .facts { display: flex; flex-wrap: wrap; gap: 8px 26px; margin-top: 14px; }
  .facts > div { display: flex; flex-direction: column; }
  .k { font-size: 11px; color: var(--text-muted); }
  .v { font-weight: 600; font-size: 14px; }
  .v.bad { color: var(--danger); }
  .offers { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 14px; }
  .tag {
    font-size: 11px; padding: 2px 8px; border-radius: 999px;
    background: var(--surface-2); border: 1px solid var(--glass-border); color: var(--text-muted);
  }
  .section-head { display: flex; justify-content: space-between; align-items: baseline; margin-bottom: 8px; }
  .small { font-size: 12.5px; margin: 0; }
  .mini { height: 24px; padding: 0 10px; font-size: 11.5px; margin-left: 8px; }
  .ok { color: var(--ok); }

  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  tr.cat th {
    text-align: left; font-size: 11px; font-weight: 600; color: var(--accent);
    text-transform: none; padding: 12px 0 4px;
  }
  tr.cat:first-child th { padding-top: 0; }
  td { padding: 6px 0; border-top: 1px solid var(--border); vertical-align: top; }
  td.name { width: 50%; padding-right: 12px; }
  td.name span { display: block; }
  td.name .mono { font-size: 11px; }
  td.value { text-align: right; word-break: break-all; font-size: 12.5px; }
  td.value.err { color: var(--danger); }

  .faults { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .fault {
    width: 100%; display: flex; align-items: center; gap: 10px; text-align: left;
    border-radius: 12px; padding: 8px 12px; background: var(--surface-2); box-shadow: none;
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
