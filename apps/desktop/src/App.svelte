<script lang="ts">
  import { nav } from "./lib/nav";
  import { connection } from "./lib/connection.svelte";

  let activeId = $state("connect");
  const active = $derived(nav.find((n) => n.id === activeId) ?? nav[0]);
  const connected = $derived(connection.info !== null);
  const sections = $derived([...new Set(nav.map((n) => n.section))]);
  const host = $derived.by(() => {
    const url = connection.info?.base_url;
    if (!url) return null;
    try {
      return new URL(url).host;
    } catch {
      return url;
    }
  });
</script>

<div class="shell">
  <aside class="glass">
    <div class="brand">
      <span class="logo" aria-hidden="true">
        <svg viewBox="0 0 24 24"><path d="M13 2 4 14h7l-1 8 9-12h-7z" /></svg>
      </span>
      <div>
        <div class="brand-name">fft-sovd-client</div>
        <div class="brand-sub">SOVD flashing</div>
      </div>
    </div>

    <nav>
      {#each sections as section}
        <div class="section">{section}</div>
        {#each nav.filter((n) => n.section === section) as item (item.id)}
          <button
            class:active={item.id === activeId}
            disabled={item.needsConnection && !connected}
            onclick={() => (activeId = item.id)}
          >
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d={item.icon} /></svg>
            {item.label}
          </button>
        {/each}
      {/each}
    </nav>

    <div class="status" title={connection.info?.base_url ?? "Not connected"}>
      <span class="dot" class:on={connected}></span>
      <div class="status-text">
        <div class="status-title">{connected ? "Connected" : "Offline"}</div>
        <div class="truncate">{host ?? "No server selected"}</div>
      </div>
    </div>
  </aside>

  <main>
    <header class="topbar">
      <div>
        <h1>{active.label}</h1>
        <p class="muted">{active.description}</p>
      </div>
      <div class="pill glass" title={connection.info?.base_url ?? "Not connected"}>
        <span class="dot" class:on={connected}></span>
        <span class="truncate">{host ?? "Not connected"}</span>
      </div>
    </header>
    <active.view />
  </main>
</div>

<style>
  .shell { display: grid; grid-template-columns: 236px 1fr; gap: 0; height: 100%; }

  aside {
    display: flex;
    flex-direction: column;
    gap: 20px;
    margin: 12px 0 12px 12px;
    padding: 18px 12px 12px;
    border-radius: 22px;
  }

  .brand { display: flex; align-items: center; gap: 10px; padding: 0 6px; }
  .logo {
    display: grid; place-items: center; flex: none;
    width: 34px; height: 34px; border-radius: 10px;
    background: var(--accent-grad); color: #fff;
    box-shadow: 0 6px 14px -6px var(--accent);
  }
  .logo svg { width: 18px; height: 18px; fill: currentColor; }
  .brand-name { font-weight: 650; font-size: 14px; letter-spacing: -0.01em; }
  .brand-sub { font-size: 11.5px; color: var(--text-muted); }

  nav { display: flex; flex-direction: column; gap: 3px; flex: 1; }
  .section {
    font-size: 11.5px; font-weight: 500; color: var(--text-muted);
    padding: 12px 10px 4px;
  }
  .section:first-child { padding-top: 0; }
  nav button {
    display: flex; align-items: center; gap: 10px;
    border: 1px solid transparent; background: transparent; box-shadow: none;
    text-align: left; color: var(--text-muted);
    padding: 8px 12px; border-radius: 12px;
  }
  nav button:hover:not(:disabled) { color: var(--text); background: var(--surface-2); box-shadow: none; }
  nav button.active {
    background: var(--glass-strong); color: var(--text); font-weight: 600;
    border-color: var(--glass-border);
    box-shadow: 0 4px 12px -6px rgb(60 40 20 / 0.25);
  }
  nav button.active svg { color: var(--accent); }
  nav svg { width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }

  .status {
    display: flex; align-items: center; gap: 10px;
    padding: 10px 12px; border-radius: 14px;
    background: var(--surface-2); border: 1px solid var(--glass-border);
    font-size: 12px; color: var(--text-muted);
  }
  .status-text { min-width: 0; }
  .status-title { color: var(--text); font-weight: 600; }
  .truncate { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--text-muted); opacity: 0.6; }
  .dot.on { background: var(--ok); opacity: 1; box-shadow: 0 0 0 3px color-mix(in srgb, var(--ok) 25%, transparent); }

  main { overflow: auto; padding: 28px 36px 40px; }

  .topbar {
    display: flex; justify-content: space-between; align-items: flex-start; gap: 16px;
    margin-bottom: 24px;
  }
  .topbar p { margin: 4px 0 0; }
  .pill {
    display: flex; align-items: center; gap: 8px;
    max-width: 280px; padding: 7px 14px 7px 12px;
    border-radius: 999px; font-size: 12.5px; font-weight: 500;
  }
</style>
