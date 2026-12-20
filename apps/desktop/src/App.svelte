<script lang="ts">
  // One window: server bar on top; when connected, components on the left,
  // flashing in the wide middle and the selected component, app or area (data,
  // operations, faults) packed into a narrower column on the right.
  import { api, errorText } from "./lib/api";
  import { connection, host, loadComponents, vehicle } from "./lib/connection.svelte";
  import ComponentList from "./views/ComponentList.svelte";
  import ComponentDetail from "./views/ComponentDetail.svelte";
  import Flash from "./views/Flash.svelte";
  import SettingsSheet from "./views/Settings.svelte";
  import Updates from "./views/Updates.svelte";
  import Activity from "./views/Activity.svelte";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { active, flashTargets, loadSettings, parseEntity, prefs, saveSettings, type ServerProfile } from "./lib/settings.svelte";

  let url = $state("http://127.0.0.1:7690/sovd");

  onMount(() => {
    loadSettings()
      .then((s) => {
        url = s.connection.url || url;
        if (s.connection.autoConnect && url.trim()) connect();
      })
      .catch(() => {});
    // macOS: the app menu's "Settings…" (Cmd+,) sends this event.
    const off = listen("app://open-settings", () => openSettings());
    return () => {
      off.then((f) => f());
    };
  });

  // Activity drawer along the bottom; remembered across launches.
  let activityOpen = $state(localStorage.getItem("activityOpen") === "1");
  function toggleActivity() {
    activityOpen = !activityOpen;
    localStorage.setItem("activityOpen", activityOpen ? "1" : "0");
  }

  function openSettings() {
    if (!prefs.value) loadSettings().catch(() => {});
    prefs.open = true;
  }

  // Ctrl+, on Linux and Windows; Cmd+, also works here if the menu misses it.
  // Cmd/Ctrl+L toggles the activity log.
  function onKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key === ",") {
      e.preventDefault();
      openSettings();
    } else if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "l") {
      e.preventDefault();
      toggleActivity();
    }
  }
  const faultTotal = $derived(vehicle.components.reduce((n, c) => n + (c.faults ?? 0), 0));
  const faultyCount = $derived(vehicle.components.filter((c) => (c.faults ?? 0) > 0).length);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const connected = $derived(connection.info !== null);
  const sovd = $derived.by(() => {
    const info = connection.info?.version_info as
      | { sovd_info?: { version?: string; vendor_info?: { name?: string; version?: string } }[] }
      | undefined;
    const list = info?.sovd_info ?? [];
    const base = (connection.info?.base_url ?? "").replace(/\/$/, "");
    // The version the client picked, else the newest listed.
    return (
      list.find((v) => (v as { base_uri?: string }).base_uri?.replace(/\/$/, "") === base) ??
      list[list.length - 1] ??
      null
    );
  });
  const vendor = $derived(
    [sovd?.vendor_info?.name, sovd?.vendor_info?.version].filter(Boolean).join(" ") || null,
  );
  const offers = $derived(
    Object.entries(connection.info?.capabilities ?? {})
      .filter(([k, v]) => typeof v === "string" && !["id", "name", "translation_id"].includes(k))
      .map(([k]) => k.replace("_", "-")),
  );

  const servers = $derived(prefs.value?.servers ?? []);
  let saveName = $state("");
  let saving = $state(false);

  // Connect through a saved server: its URL, token and flash targets.
  function connectTo(p: ServerProfile) {
    url = p.url;
    connect(undefined, p);
  }

  async function saveServer(e: SubmitEvent) {
    e.preventDefault();
    const name = saveName.trim();
    if (!name || !url.trim() || !prefs.value) return;
    const s = $state.snapshot(prefs.value);
    s.servers = [...(s.servers ?? []).filter((p) => p.name.toLowerCase() !== name.toLowerCase()), { name, url: url.trim() }];
    await saveSettings(s).catch((err) => (error = errorText(err)));
    saveName = "";
    saving = false;
  }

  async function connect(e?: SubmitEvent, profile: ServerProfile | null = null) {
    e?.preventDefault();
    busy = true;
    error = null;
    try {
      connection.info = await api.connect(url.trim(), profile?.name ?? null);
      active.server = profile;
      // The backend may have remembered this URL in the settings.
      loadSettings().catch(() => {});
      loadComponents();
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }

  async function disconnect() {
    await api.disconnect();
    connection.info = null;
    active.server = null;
    vehicle.components = [];
    vehicle.selected = null;
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="shell" class:offline={!connected} class:with-activity={activityOpen}>
  <header class="topbar glass">
    <div class="brand">
      <span class="logo" aria-hidden="true">
        <svg viewBox="0 0 24 24"><path d="M13 2 4 14h7l-1 8 9-12h-7z" /></svg>
      </span>
      <div>
        <div class="brand-name">fft-sovd-client</div>
        <div class="brand-sub">SOVD diagnostics &amp; flashing</div>
      </div>
    </div>

    {#if connected && connection.info}
      <div class="server">
        <span class="dot on"></span>
        <div class="stat">
          <div class="stat-label">Server</div>
          <div class="stat-value" title={connection.info.base_url}>{#if active.server}{active.server.name} <span class="of mono">{host(connection.info.base_url)}</span>{:else}<span class="mono">{host(connection.info.base_url)}</span>{/if}{#if connection.info.token_in_clear}
            <span class="insecure" title="The token is sent unencrypted over plain http. Use https where you can.">⚠ http</span>{/if}</div>
        </div>
        <div class="stat">
          <div class="stat-label">SOVD</div>
          <div class="stat-value">{sovd?.version ?? "?"}</div>
        </div>
        {#if vendor}
          <div class="stat">
            <div class="stat-label">Vendor</div>
            <div class="stat-value">{vendor}</div>
          </div>
        {/if}
        <div class="stat">
          <div class="stat-label">Components</div>
          <div class="stat-value">{vehicle.loading ? "…" : vehicle.components.length}</div>
        </div>
        <div class="stat" title="Faults stored on all components (fft-sovd overview)">
          <div class="stat-label">Faults</div>
          <div class="stat-value" class:bad={faultTotal > 0}>{faultTotal}{#if faultTotal}<span class="of">on {faultyCount} {faultyCount === 1 ? "ECU" : "ECUs"}</span>{/if}</div>
        </div>
        <div class="stat wide">
          <div class="stat-label">Offers</div>
          <div class="stat-value small">{offers.join(" · ") || "–"}</div>
        </div>
      </div>
      <button onclick={disconnect}>Disconnect</button>
    {:else}
      <div class="server"><span class="dot"></span><span class="muted">Not connected</span></div>
    {/if}
    <button
      class="gear"
      class:active={activityOpen}
      onclick={toggleActivity}
      title="Activity log ({navigator.platform.startsWith('Mac') ? '⌘' : 'Ctrl+'}L)"
      aria-label="Activity log"
      aria-pressed={activityOpen}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 12h4l3 8 4-16 3 8h4" /></svg>
    </button>
    <button class="gear" onclick={openSettings} title="Settings ({navigator.platform.startsWith('Mac') ? '⌘' : 'Ctrl+'},)" aria-label="Settings">
      <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3" /><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" /></svg>
    </button>
  </header>

  {#if connected}
    <aside class="col list">
      <div class="grow"><ComponentList /></div>
      <Updates
        on={flashTargets().updatesOn.trim() ? parseEntity(flashTargets().updatesOn) : null}
        reloadKey={vehicle.updatesRevision}
      />
    </aside>
    <section class="col flash"><Flash /></section>
    <section class="col detail"><ComponentDetail /></section>
  {:else}
    <section class="welcome">
      <form class="card" onsubmit={connect}>
        <h2>Connect to a SOVD server</h2>
        <p class="muted">
          Enter the server root, e.g. <span class="mono">http://host:7690/sovd</span>. The SOVD
          version is read from its <span class="mono">version-info</span>; a versioned address such
          as <span class="mono">…/sovd/v1</span> works too.
        </p>
        <div class="row">
          <input bind:value={url} placeholder="http://127.0.0.1:7690/sovd" spellcheck="false" aria-label="Server URL" />
          <button class="primary" disabled={busy || !url.trim()}>{busy ? "Connecting…" : "Connect"}</button>
        </div>
        {#if error}<p class="error">{error}</p>{/if}
        {#if servers.length}
          <div class="saved">
            <span class="hint muted">Saved servers</span>
            <div class="pills">
              {#each servers as p (p.name)}
                <button type="button" class="pill" onclick={() => connectTo(p)} disabled={busy} title="{p.url}{p.uploadTo ? ` · uploads to ${p.uploadTo}` : ''} (fft-sovd --server {p.name})">
                  <span class="pill-name">{p.name}</span><span class="pill-url mono">{host(p.url)}</span>
                </button>
              {/each}
            </div>
          </div>
        {/if}
        <p class="hint muted">
          Defaults, timeout and token are in Settings ({navigator.platform.startsWith("Mac") ? "⌘," : "Ctrl+,"}).
        </p>
        <p class="hint muted">
          No server at hand? Run <span class="mono">server/start.sh</span> from the repository for a local
          test server with flashable demo ECUs.
        </p>
      </form>
      <form class="save-server" onsubmit={saveServer}>
        {#if saving}
          <input bind:value={saveName} placeholder="Name, e.g. bench" aria-label="Server name" spellcheck="false" />
          <button class="mini" disabled={!saveName.trim() || !url.trim()}>Save</button>
          <button type="button" class="mini" onclick={() => (saving = false)}>Cancel</button>
        {:else}
          <button type="button" class="link" onclick={() => (saving = true)} disabled={!url.trim()}>Save this address as a server…</button>
        {/if}
      </form>
    </section>
  {/if}
  {#if activityOpen}
    <div class="drawer"><Activity onclose={toggleActivity} /></div>
  {/if}
</div>

{#if prefs.open}<SettingsSheet />{/if}

<style>
  .shell {
    height: 100%;
    display: grid;
    grid-template-columns: minmax(250px, 270px) minmax(480px, 1fr) minmax(300px, 360px);
    grid-template-rows: auto minmax(0, 1fr);
    gap: 12px;
    padding: 12px;
  }
  .shell.offline { grid-template-columns: 1fr; }
  .shell.with-activity { grid-template-rows: auto minmax(0, 1fr) minmax(150px, 30%); }
  .drawer { grid-column: 1 / -1; min-height: 0; }
  .gear.active { color: var(--accent); background: var(--accent-soft); }

  .topbar {
    grid-column: 1 / -1;
    display: flex; align-items: center; gap: 20px;
    padding: 10px 14px 10px 16px; border-radius: 20px;
  }
  .brand { display: flex; align-items: center; gap: 10px; flex: none; }
  .logo {
    display: grid; place-items: center; flex: none;
    width: 34px; height: 34px; border-radius: 10px;
    background: var(--accent-grad); color: #fff;
    box-shadow: 0 6px 14px -6px var(--accent);
  }
  .logo svg { width: 18px; height: 18px; fill: currentColor; }
  .brand-name { font-weight: 650; font-size: 14px; letter-spacing: -0.01em; }
  .brand-sub { font-size: 11.5px; color: var(--text-muted); }

  .server {
    flex: 1; min-width: 0; display: flex; align-items: center; gap: 22px;
    padding-left: 20px; border-left: 1px solid var(--border);
  }
  .stat { min-width: 0; }
  .stat.wide { flex: 1; }
  .stat-label { font-size: 11px; color: var(--text-muted); }
  .stat-value { font-weight: 600; font-size: 13.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .stat-value.small { font-weight: 500; font-size: 12.5px; }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--text-muted); opacity: 0.6; }
  .dot.on { background: var(--ok); opacity: 1; box-shadow: 0 0 0 3px color-mix(in srgb, var(--ok) 25%, transparent); }

  .gear { width: 36px; height: 36px; padding: 0; display: grid; place-items: center; flex: none; }
  .gear svg { width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }

  .col { min-height: 0; min-width: 0; overflow: auto; }
  .list { display: flex; flex-direction: column; gap: 12px; overflow: hidden; }
  .list .grow { flex: 1; min-height: 160px; }

  .welcome { display: grid; place-content: center; justify-items: center; gap: 10px; }
  .saved { display: flex; flex-direction: column; gap: 6px; }
  .pills { display: flex; flex-wrap: wrap; gap: 8px; }
  .pill { height: auto; padding: 7px 14px; border-radius: 14px; display: flex; flex-direction: column; align-items: flex-start; gap: 1px; }
  .pill-name { font-weight: 600; font-size: 13px; }
  .pill-url { font-size: 11px; color: var(--text-muted); }
  .save-server { display: flex; gap: 8px; align-items: center; }
  .save-server input { height: 30px; width: 200px; font-size: 12.5px; }
  .save-server .mini { height: 30px; padding: 0 12px; font-size: 12px; }
  .link { background: none; border: none; box-shadow: none; padding: 0; height: auto; color: var(--text-muted); font-size: 12.5px; text-decoration: underline; cursor: pointer; }
  .welcome form { width: min(620px, 100%); display: flex; flex-direction: column; gap: 12px; }
  .welcome p { margin: 0; }
  .row { display: flex; gap: 10px; }
  .row input { flex: 1; height: 42px; }
  .row button { height: 42px; padding: 0 22px; }
  .hint { font-size: 12.5px; }

  @media (max-width: 1180px) {
    /* Two columns: flashing keeps a fixed tall slot, the details follow below it. */
    .shell { grid-template-columns: minmax(220px, 250px) minmax(0, 1fr); grid-template-rows: auto minmax(620px, auto) auto; }
    .list { grid-row: 2 / span 2; }
    .detail { grid-column: 2; overflow: visible; }
    .shell { overflow: auto; }
    .shell.with-activity { grid-template-rows: auto minmax(620px, auto) auto 260px; }
  }
  .stat-value.bad { color: var(--danger); }
  .stat-value .of { margin-left: 4px; font-weight: 500; font-size: 12px; color: var(--text-muted); }
  .insecure { margin-left: 6px; font-size: 11px; font-weight: 600; color: var(--c-bad); }
</style>
