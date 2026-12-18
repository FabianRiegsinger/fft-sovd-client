<script lang="ts">
  import { nav } from "./lib/nav";
  import { connection } from "./lib/connection.svelte";

  let activeId = $state("connect");
  const active = $derived(nav.find((n) => n.id === activeId) ?? nav[0]);
  const connected = $derived(connection.info !== null);
</script>

<div class="shell">
  <aside>
    <div class="brand">
      <span class="logo">F</span>
      <span>fft-sovd-client</span>
    </div>
    <nav>
      {#each nav as item (item.id)}
        <button
          class:active={item.id === activeId}
          disabled={item.needsConnection && !connected}
          onclick={() => (activeId = item.id)}
        >
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d={item.icon} /></svg>
          {item.label}
        </button>
      {/each}
    </nav>
    <div class="status" title={connection.info?.base_url ?? "Not connected"}>
      <span class="dot" class:on={connected}></span>
      <span class="truncate">{connected ? connection.info?.base_url : "Not connected"}</span>
    </div>
  </aside>

  <main>
    <active.view />
  </main>
</div>

<style>
  .shell { display: grid; grid-template-columns: 220px 1fr; height: 100%; }

  aside {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 18px 12px;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }

  .brand { display: flex; align-items: center; gap: 10px; padding: 0 8px; font-weight: 600; font-size: 15px; }
  .logo {
    display: grid; place-items: center;
    width: 28px; height: 28px; border-radius: 8px;
    background: var(--accent); color: #fff; font-size: 14px;
  }

  nav { display: flex; flex-direction: column; gap: 2px; flex: 1; }
  nav button {
    display: flex; align-items: center; gap: 10px;
    border: none; background: transparent; text-align: left;
    color: var(--text-muted); padding: 8px 10px;
  }
  nav button:hover:not(:disabled) { color: var(--text); }
  nav button.active { background: var(--accent-soft); color: var(--accent); }
  nav svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }

  .status {
    display: flex; align-items: center; gap: 8px;
    padding: 10px; border-radius: var(--radius-sm);
    background: var(--surface-2); font-size: 12px; color: var(--text-muted);
  }
  .truncate { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--text-muted); }
  .dot.on { background: var(--ok); box-shadow: 0 0 0 3px color-mix(in srgb, var(--ok) 25%, transparent); }

  main { overflow: auto; padding: 32px 40px; }
</style>
