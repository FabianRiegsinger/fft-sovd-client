<script lang="ts">
  import { api, errorText } from "../lib/api";
  import { connection } from "../lib/connection.svelte";

  // GUESS: default port/prefix; the OpenSOVD gateway address depends on the setup.
  let baseUrl = $state("http://localhost:7690/sovd/v1");
  let busy = $state(false);
  let error = $state<string | null>(null);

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

<header>
  <h1>Connection</h1>
  <p class="muted">Point fft-sovd-client at a SOVD server or gateway (ISO 17978). It checks the address by reading <span class="mono">version-info</span>.</p>
</header>

<section class="card">
  {#if connection.info}
    <div class="row">
      <div>
        <h2>Connected</h2>
        <p class="mono muted">{connection.info.base_url}</p>
      </div>
      <button onclick={disconnect}>Disconnect</button>
    </div>
    <h2 class="sub">Supported SOVD versions</h2>
    <pre class="mono">{JSON.stringify(connection.info.version_info, null, 2)}</pre>
  {:else}
    <form onsubmit={connect}>
      <label for="url">Server URL</label>
      <div class="row">
        <input id="url" bind:value={baseUrl} placeholder="https://gateway.local/sovd/v1" spellcheck="false" />
        <button class="primary" disabled={busy || !baseUrl.trim()}>{busy ? "Connecting…" : "Connect"}</button>
      </div>
      {#if error}<p class="error">{error}</p>{/if}
    </form>
  {/if}
</section>

<style>
  header { margin-bottom: 24px; }
  header p { margin: 6px 0 0; }
  section { max-width: 640px; }
  label { display: block; font-weight: 500; margin-bottom: 6px; }
  .row { display: flex; gap: 10px; align-items: center; justify-content: space-between; }
  .row input { flex: 1; }
  .sub { margin: 20px 0 8px; }
  pre { margin: 0; padding: 12px; background: var(--surface-2); border-radius: var(--radius-sm); overflow: auto; }
  p.mono { margin: 2px 0 0; }
</style>
