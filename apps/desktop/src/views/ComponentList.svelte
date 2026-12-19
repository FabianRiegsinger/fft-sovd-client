<script lang="ts">
  // Left column: every component with its software version and fault count.
  import { loadComponents, vehicle } from "../lib/connection.svelte";

  let filter = $state("");
  const shown = $derived(
    vehicle.components.filter((c) =>
      `${c.id} ${c.name} ${(c.tags ?? []).join(" ")}`.toLowerCase().includes(filter.trim().toLowerCase()),
    ),
  );

  // Two-letter badge from the name, e.g. "Body Control Module" -> "BC".
  function initials(name: string): string {
    const words = name.split(/[\s_-]+/).filter(Boolean);
    const s = words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? "?").slice(0, 2);
    return s.toUpperCase();
  }
</script>

<div class="panel glass">
  <div class="head">
    <h2>Components</h2>
    <button class="icon" title="Reload components" aria-label="Reload components" onclick={loadComponents} disabled={vehicle.loading}>
      <svg viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7" /></svg>
    </button>
  </div>
  <input class="filter" placeholder="Filter by id, name or tag" bind:value={filter} spellcheck="false" />

  {#if vehicle.error}
    <p class="error small">{vehicle.error}</p>
  {:else if vehicle.loading && vehicle.components.length === 0}
    <p class="muted small">Loading…</p>
  {:else if shown.length === 0}
    <p class="muted small">{vehicle.components.length ? "No match." : "The server reports no components."}</p>
  {/if}

  <ul>
    {#each shown as c (c.id)}
      <li>
        <button class="item" class:active={vehicle.selected === c.id} onclick={() => (vehicle.selected = c.id)}>
          <span class="chip-icon">{initials(c.name || c.id)}</span>
          <span class="text">
            <span class="name">{c.name || c.id}</span>
            <span class="meta">
              <span class="mono">{c.id}</span>
              {#if c.version}<span class="ver mono" title="Installed software (sw.version)">{c.version}</span>{/if}
            </span>
          </span>
          {#if c.faults}
            <span class="badge" title="{c.faults} fault{c.faults === 1 ? '' : 's'}">{c.faults}</span>
          {/if}
        </button>
      </li>
    {/each}
  </ul>
</div>

<style>
  .panel { height: 100%; display: flex; flex-direction: column; gap: 10px; padding: 14px 10px 10px; border-radius: 20px; }
  .head { display: flex; align-items: center; justify-content: space-between; padding: 0 6px; }
  .icon { width: 30px; height: 30px; padding: 0; display: grid; place-items: center; }
  .icon svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
  .filter { height: 34px; font-size: 13px; }
  .small { font-size: 12.5px; margin: 4px 6px; }
  ul { list-style: none; margin: 0; padding: 0; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .item {
    width: 100%; display: flex; align-items: center; gap: 10px; text-align: left;
    padding: 8px 10px; border-radius: 14px; border: 1px solid transparent; background: transparent; box-shadow: none;
  }
  .item:hover:not(:disabled) { background: var(--surface-2); box-shadow: none; }
  .item.active { background: var(--glass-strong); border-color: var(--glass-border); box-shadow: 0 4px 12px -6px rgb(60 40 20 / 0.25); }
  .item .chip-icon { width: 34px; height: 34px; font-size: 11.5px; }
  .item.active .chip-icon { background: var(--accent-grad); color: #fff; border-color: transparent; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { font-weight: 600; font-size: 13.5px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { display: flex; gap: 8px; font-size: 11.5px; color: var(--text-muted); overflow: hidden; white-space: nowrap; }
  .meta .mono { font-size: 11.5px; }
  .ver { color: var(--accent); }
  .badge {
    flex: none; min-width: 20px; height: 20px; padding: 0 6px; border-radius: 999px;
    display: grid; place-items: center; font-size: 11px; font-weight: 700;
    background: color-mix(in srgb, var(--danger) 16%, transparent); color: var(--danger);
  }
</style>
