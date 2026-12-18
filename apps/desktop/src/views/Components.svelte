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

  // Two-letter badge from the name, e.g. "Body Control Module" -> "BC".
  function initials(c: Component): string {
    const words = (c.name || c.id).split(/[\s_-]+/).filter(Boolean);
    const s = words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? "?").slice(0, 2);
    return s.toUpperCase();
  }

  load();
</script>

<div class="toolbar">
  <span class="muted">{loading ? "Loading…" : `${items.length} component${items.length === 1 ? "" : "s"}`}</span>
  <button onclick={load} disabled={loading}>Refresh</button>
</div>

{#if error}
  <div class="card error">{error}</div>
{:else if !loading && items.length === 0}
  <div class="card muted">The server reports no components.</div>
{:else if items.length > 0}
  <div class="grid">
    {#each items as c (c.id)}
      <div class="card item">
        <span class="chip-icon">{initials(c)}</span>
        <div class="text">
          <h2>{c.name || c.id}</h2>
          <p class="mono muted">{c.id}</p>
        </div>
      </div>
    {/each}
  </div>
{/if}

<style>
  .toolbar { display: flex; justify-content: space-between; align-items: center; margin-bottom: 14px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 14px; }
  .item { display: flex; align-items: center; gap: 14px; padding: 16px 18px; }
  .text { min-width: 0; }
  .text h2, .text p { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .text p { margin: 2px 0 0; }
</style>
