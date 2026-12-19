<script lang="ts">
  // Left column: the server's components (with software version and fault
  // count), apps and areas. A click selects the entity for the detail view.
  import type { EntityKind } from "../lib/flash";
  import { loadComponents, select, vehicle, type ComponentSummary } from "../lib/connection.svelte";

  type Tab = "component" | "app" | "area";
  const TABS: { kind: Tab; label: string }[] = [
    { kind: "component", label: "Components" },
    { kind: "app", label: "Apps" },
    { kind: "area", label: "Areas" },
  ];
  // Follows the selection (e.g. a related app clicked in the detail view).
  let tab = $state<Tab>("component");
  $effect(() => {
    const k: EntityKind = vehicle.selectedKind;
    if (k !== "function") tab = k;
  });

  const pool = $derived<ComponentSummary[]>(
    tab === "component" ? vehicle.components : tab === "app" ? vehicle.apps : vehicle.areas,
  );
  const label = $derived(TABS.find((t) => t.kind === tab)?.label.toLowerCase() ?? "entities");

  let filter = $state("");
  const shown = $derived(
    pool.filter((c) =>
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
    <div class="seg" role="tablist" aria-label="Entity type">
      {#each TABS as t}
        <button role="tab" aria-selected={tab === t.kind} class:on={tab === t.kind} onclick={() => (tab = t.kind)}>
          {t.label}
          <span class="count">{(t.kind === "component" ? vehicle.components : t.kind === "app" ? vehicle.apps : vehicle.areas).length}</span>
        </button>
      {/each}
    </div>
    <button class="icon" title="Reload entities" aria-label="Reload entities" onclick={loadComponents} disabled={vehicle.loading}>
      <svg viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7" /></svg>
    </button>
  </div>
  <input class="filter" placeholder="Filter by id, name or tag" bind:value={filter} spellcheck="false" />

  {#if vehicle.error}
    <p class="error small">{vehicle.error}</p>
  {:else if vehicle.loading && vehicle.components.length === 0}
    <p class="muted small">Loading…</p>
  {:else if shown.length === 0}
    <p class="muted small">{pool.length ? "No match." : `The server reports no ${label}.`}</p>
  {/if}

  <ul>
    {#each shown as c (c.id)}
      <li>
        <button class="item" class:active={vehicle.selectedKind === tab && vehicle.selected === c.id} onclick={() => select({ kind: tab, id: c.id })}>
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
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 0 2px 0 4px; }
  .seg { flex: 1; display: flex; gap: 2px; padding: 3px; border-radius: 999px; background: var(--surface-2); border: 1px solid var(--glass-border); }
  .seg button {
    flex: 1; height: 26px; padding: 0 6px; font-size: 12px; border-radius: 999px;
    border: none; background: transparent; box-shadow: none; color: var(--text-muted);
    display: flex; align-items: center; justify-content: center; gap: 4px;
  }
  .seg button:hover:not(.on) { background: transparent; color: var(--text); box-shadow: none; }
  .seg button.on { background: var(--glass-strong); color: var(--text); font-weight: 600; box-shadow: 0 2px 6px -3px rgb(60 40 20 / 0.3); }
  .count { font-size: 10.5px; opacity: 0.65; font-weight: 500; }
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
