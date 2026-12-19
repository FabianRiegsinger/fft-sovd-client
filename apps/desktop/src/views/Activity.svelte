<script lang="ts">
  // The activity log as a drawer along the bottom of the window
  // (`fft-sovd log show --follow`): every connection, command, flash step
  // and per-stage profile the app and the CLI wrote, refreshed while open.
  import { api, errorText, type ActivityEntry } from "../lib/api";
  import { onDestroy } from "svelte";

  let { onclose }: { onclose: () => void } = $props();

  const CATEGORIES = ["usage", "flash", "detail", "profile"] as const;
  const SOURCES = ["app", "cli"] as const;

  let categories = $state<string[]>(["usage", "flash", "profile"]);
  let sources = $state<string[]>([]);
  let search = $state("");
  let entries = $state<ActivityEntry[]>([]);
  let path = $state<string | null>(null);
  let enabled = $state(true);
  let error = $state<string | null>(null);
  let paused = $state(false);
  let listEl = $state<HTMLDivElement | null>(null);

  async function load() {
    try {
      const v = await api.readActivity({
        max: 400,
        sources,
        categories: categories.length === CATEGORIES.length ? [] : categories,
        contains: search.trim() || null,
      });
      const el = listEl;
      const atBottom = !el || el.scrollHeight - el.scrollTop - el.clientHeight < 40;
      entries = v.entries;
      path = v.path;
      enabled = v.enabled;
      error = null;
      // Follow the newest line unless the user scrolled up (after render).
      if (atBottom) setTimeout(() => listEl && (listEl.scrollTop = listEl.scrollHeight));
    } catch (e) {
      error = errorText(e);
    }
  }

  // Reload when a filter changes, then every 2 s unless paused.
  $effect(() => {
    void categories.length;
    void sources.length;
    void search;
    load();
  });
  const timer = setInterval(() => {
    if (!paused) load();
  }, 2000);
  onDestroy(() => clearInterval(timer));

  function toggle(list: string[], v: string): string[] {
    return list.includes(v) ? list.filter((x) => x !== v) : [...list, v];
  }

  function time(t: string): string {
    // 2026-12-19T00:12:03.123Z -> local HH:MM:SS
    const d = new Date(t);
    return Number.isNaN(d.getTime()) ? t : d.toLocaleTimeString();
  }

  function outcome(e: ActivityEntry): string {
    if (e.category === "usage" && /-> error/.test(e.text)) return "bad";
    if (e.category === "flash" && /failed/.test(e.text)) return "bad";
    if (e.category === "profile") return "good";
    return "";
  }

  async function copy() {
    const text = entries.map((e) => `${e.time} ${e.source} [${e.category}] ${e.text}`).join("\n");
    await navigator.clipboard.writeText(text);
  }
</script>

<section class="activity glass" aria-label="Activity log">
  <header>
    <h2>Activity</h2>
    <div class="chips" role="group" aria-label="Kinds">
      {#each CATEGORIES as c}
        <button class="chip" class:on={categories.includes(c)} onclick={() => (categories = toggle(categories, c))}>{c}</button>
      {/each}
    </div>
    <div class="chips" role="group" aria-label="Written by">
      {#each SOURCES as s}
        <button class="chip" class:on={sources.includes(s)} onclick={() => (sources = toggle(sources, s))} title="Only lines the {s === 'app' ? 'desktop app' : 'CLI'} wrote">{s}</button>
      {/each}
    </div>
    <input class="search" bind:value={search} placeholder="Filter text" spellcheck="false" aria-label="Filter text" />
    <span class="spacer"></span>
    {#if path}
      <span class="file muted" title={path}>{enabled ? "" : "Logging off · "}<span class="mono">{path.split(/[\\/]/).pop()}</span></span>
      <button class="mini" onclick={() => api.revealLogFile()}>Show in folder</button>
    {/if}
    <button class="mini" onclick={() => (paused = !paused)} title="Stop refreshing every 2 s">{paused ? "Resume" : "Pause"}</button>
    <button class="mini" onclick={copy} disabled={entries.length === 0}>Copy</button>
    <button class="mini icon" onclick={onclose} aria-label="Close activity" title="Close">✕</button>
  </header>
  {#if error}
    <p class="error small">{error}</p>
  {:else if entries.length === 0}
    <p class="muted small empty">
      {path ? "Nothing logged yet that matches." : "No log location on this system."}
      The CLI logs here too with <span class="mono">--log-file</span> or <span class="mono">fft-sovd config set logging.cli true</span>.
    </p>
  {:else}
    <div class="rows" bind:this={listEl}>
      {#each entries as e, i (i)}
        <div class="row {e.category} {outcome(e)}">
          <time class="mono" title={e.time}>{time(e.time)}</time>
          <span class="src {e.source}">{e.source}</span>
          <span class="cat">{e.category}</span>
          <span class="text mono">{e.text}</span>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .activity {
    display: flex; flex-direction: column; min-height: 0; height: 100%;
    border-radius: 20px; padding: 10px 14px 12px; gap: 8px;
  }
  header { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  h2 { margin: 0; white-space: nowrap; }
  .chips { display: flex; gap: 4px; }
  .chip {
    height: 24px; padding: 0 10px; font-size: 11.5px; border-radius: 999px;
    background: var(--surface-2); color: var(--text-muted); border: 1px solid var(--border);
  }
  .chip.on { background: var(--accent-soft); color: var(--accent); border-color: transparent; font-weight: 600; }
  .search { height: 26px; width: 180px; font-size: 12px; padding: 0 10px; }
  .spacer { flex: 1; }
  .file { font-size: 11.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 260px; }
  .mini { height: 26px; padding: 0 10px; font-size: 11.5px; white-space: nowrap; }
  .mini.icon { width: 26px; padding: 0; }
  .small { font-size: 12.5px; margin: 0; }
  .empty { padding: 6px 2px; }
  .rows { flex: 1; min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 1px; }
  .row {
    display: grid; grid-template-columns: 74px 30px 52px minmax(0, 1fr); gap: 8px; align-items: baseline;
    padding: 3px 8px; border-radius: 8px; font-size: 11.5px;
  }
  .row:nth-child(odd) { background: var(--surface-2); }
  .row time { color: var(--text-muted); font-size: 11px; }
  .src { font-size: 10.5px; color: var(--text-muted); text-transform: uppercase; letter-spacing: 0.04em; }
  .src.cli { color: var(--accent); }
  .cat { font-size: 10.5px; color: var(--text-muted); }
  .text { white-space: pre-wrap; word-break: break-word; font-size: 11.5px; }
  .row.detail .text { color: var(--text-muted); }
  .row.bad .text { color: var(--danger); }
  .row.good .text { color: var(--ok); font-weight: 600; }
</style>
