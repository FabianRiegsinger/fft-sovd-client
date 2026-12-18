<script lang="ts">
  import { api, errorText, type Component } from "../lib/api";

  let items = $state<Component[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);

  async function load() {
    loading = true;
    error = null;
    try {
      items = await api.listComponents();
    } catch (err) {
      error = errorText(err);
    } finally {
      loading = false;
    }
  }

  load();
</script>

<header>
  <div>
    <h1>Components</h1>
    <p class="muted">ECUs and other components the server exposes.</p>
  </div>
  <button onclick={load} disabled={loading}>Refresh</button>
</header>

{#if error}
  <p class="error">{error}</p>
{:else if loading}
  <p class="muted">Loading…</p>
{:else if items.length === 0}
  <div class="card muted">The server reports no components.</div>
{:else}
  <div class="grid">
    {#each items as c (c.id)}
      <div class="card">
        <h2>{c.name || c.id}</h2>
        <p class="mono muted">{c.id}</p>
      </div>
    {/each}
  </div>
{/if}

<style>
  header { display: flex; justify-content: space-between; align-items: flex-start; margin-bottom: 24px; }
  header p { margin: 6px 0 0; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; }
  .grid p { margin: 4px 0 0; }
</style>
