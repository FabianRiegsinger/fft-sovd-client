<script lang="ts">
  import { api, errorText } from "../lib/api";
  import { connection } from "../lib/connection.svelte";

  // GUESS: default port/prefix; the OpenSOVD gateway address depends on the setup.
  let baseUrl = $state("http://localhost:7690/sovd/v1");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let componentCount = $state<number | null>(null);

  // Newest SOVD version the server lists in `version-info` (`sovd_info[].version`).
  const sovdVersion = $derived.by(() => {
    const info = connection.info?.version_info as { sovd_info?: { version?: string }[] } | undefined;
    const versions = (info?.sovd_info ?? []).map((v) => v.version).filter((v): v is string => !!v);
    return versions.length ? versions[versions.length - 1] : null;
  });
  const host = $derived.by(() => {
    const url = connection.info?.base_url ?? "";
    try {
      return new URL(url).host;
    } catch {
      return url;
    }
  });

  $effect(() => {
    if (!connection.info) {
      componentCount = null;
      return;
    }
    api.listComponents().then((c) => (componentCount = c.length)).catch(() => (componentCount = null));
  });

  async function connect(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = null;
    try {
      connection.info = await api.connect(baseUrl.trim());
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }

  async function disconnect() {
    await api.disconnect();
    connection.info = null;
  }
</script>

{#if connection.info}
  <div class="stats glass">
    <div class="stat">
      <span class="chip-icon"><svg viewBox="0 0 24 24"><path d="M4 6h16v5H4zM4 13h16v5H4zM8 8.5h.01M8 15.5h.01" /></svg></span>
      <div><div class="stat-label">Server</div><div class="stat-value truncate" title={connection.info.base_url}>{host}</div></div>
    </div>
    <div class="stat">
      <span class="chip-icon"><svg viewBox="0 0 24 24"><path d="M7 4h10v16H7zM10 8h4M10 12h4" /></svg></span>
      <div><div class="stat-label">SOVD version</div><div class="stat-value">{sovdVersion ?? "unknown"}</div></div>
    </div>
    <div class="stat">
      <span class="chip-icon"><svg viewBox="0 0 24 24"><path d="M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z" /></svg></span>
      <div><div class="stat-label">Components</div><div class="stat-value">{componentCount ?? "–"}</div></div>
    </div>
  </div>

  <section class="card">
    <div class="row">
      <div>
        <h2>Connected</h2>
        <p class="mono muted">{connection.info.base_url}</p>
      </div>
      <button onclick={disconnect}>Disconnect</button>
    </div>
    <h2 class="sub">version-info</h2>
    <pre class="mono">{JSON.stringify(connection.info.version_info, null, 2)}</pre>
  </section>
{:else}
  <section class="card">
    <form onsubmit={connect}>
      <h2>Server</h2>
      <p class="muted lead">It checks the address by reading <span class="mono">version-info</span>.</p>
      <label for="url">Server URL</label>
      <div class="row">
        <input id="url" bind:value={baseUrl} placeholder="https://gateway.local/sovd/v1" spellcheck="false" />
        <button class="primary" disabled={busy || !baseUrl.trim()}>{busy ? "Connecting…" : "Connect"}</button>
      </div>
      {#if error}<p class="error">{error}</p>{/if}
    </form>
  </section>
{/if}

<style>
  section { max-width: 760px; }
  .stats {
    display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px;
    max-width: 760px; padding: 14px; margin-bottom: 16px;
  }
  .stat { display: flex; align-items: center; gap: 12px; min-width: 0; padding: 4px 8px; }
  .stat > div { min-width: 0; }
  .stat-label { font-size: 12px; color: var(--text-muted); }
  .stat-value { font-size: 17px; font-weight: 650; letter-spacing: -0.01em; }
  .truncate { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .lead { margin: 2px 0 18px; }
  label { display: block; font-weight: 500; font-size: 12.5px; color: var(--text-muted); margin-bottom: 6px; }
  .row { display: flex; gap: 10px; align-items: center; justify-content: space-between; }
  .row input { flex: 1; height: 40px; }
  .row button { height: 40px; padding: 0 20px; }
  .sub { margin: 22px 0 8px; font-size: 12.5px; color: var(--text-muted); font-weight: 500; }
  pre {
    margin: 0; padding: 14px; overflow: auto;
    background: var(--surface-2); border: 1px solid var(--glass-border); border-radius: var(--radius-sm);
  }
  p.mono { margin: 2px 0 0; }
</style>
