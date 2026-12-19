<script lang="ts">
  // Updates registered on the server (`fft-sovd updates`). Every flash run
  // registers one, so finished ones pile up; "Clean up" deletes them.
  import { api, errorText, formatSize, type UpdateSummary } from "../lib/api";
  import type { EntityRef } from "../lib/flash";

  let { on, reloadKey = 0 }: { on: EntityRef | null; reloadKey?: number } = $props();

  let items = $state<UpdateSummary[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let busy = $state(false);

  const finished = $derived(items.filter((u) => isFinished(u)).length);

  $effect(() => {
    void reloadKey;
    void on;
    load();
  });

  async function load() {
    loading = true;
    error = null;
    try {
      items = await api.listUpdates(on);
    } catch (e) {
      error = errorText(e);
    } finally {
      loading = false;
    }
  }

  function isFinished(u: UpdateSummary): boolean {
    const s = u.status;
    if (!s) return false;
    return s.status === "failed" || (s.phase === "execute" && s.status === "completed");
  }

  function label(u: UpdateSummary): string {
    const s = u.status;
    if (!s) return "registered";
    if (s.status === "inProgress") return `${s.phase === "prepare" ? "preparing" : "flashing"} ${s.progress ?? 0}%`;
    if (s.status === "failed") return `${s.phase} failed`;
    if (s.status === "completed") return s.phase === "execute" ? "flashed" : "prepared";
    return `${s.phase} ${s.status}`;
  }

  async function remove(id: string) {
    busy = true;
    try {
      await api.deleteUpdate(on, id);
      items = items.filter((u) => u.id !== id);
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function prune() {
    busy = true;
    try {
      const gone = await api.pruneUpdates(on);
      items = items.filter((u) => !gone.includes(u.id));
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="card">
  <div class="head">
    <h2>Server updates</h2>
    <span class="tools">
      <button class="mini" onclick={prune} disabled={busy || finished === 0} title="Delete every completed or failed update">
        Clean up{finished ? ` (${finished})` : ""}
      </button>
      <button class="mini icon" onclick={load} disabled={loading} title="Refresh" aria-label="Refresh updates">↻</button>
    </span>
  </div>
  {#if error}
    <p class="error small">{error}</p>
  {:else if items.length === 0}
    <p class="muted small">{loading ? "Loading…" : "No updates registered."}</p>
  {:else}
    <ul>
      {#each items as u (u.id)}
        <li>
          <span class="text">
            <span class="name">{u.detail?.update_name ?? u.id}</span>
            <span class="id mono" title={u.id}>{u.id}{u.detail ? ` · ${formatSize(u.detail.size)}` : ""}</span>
          </span>
          <span class="chip {u.status?.status ?? 'registered'}">{label(u)}</span>
          <button class="x" aria-label="Delete {u.id}" title="Delete" onclick={() => remove(u.id)} disabled={busy}>✕</button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .card { padding: 16px 18px; display: flex; flex-direction: column; gap: 10px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .tools { display: flex; gap: 6px; }
  .mini { height: 26px; padding: 0 10px; font-size: 11.5px; white-space: nowrap; }
  .mini.icon { width: 26px; padding: 0; }
  h2 { white-space: nowrap; }
  .small { font-size: 12.5px; margin: 0; }
  .card { border-radius: 20px; padding: 14px 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-height: 260px; overflow: auto; }
  li { display: flex; align-items: center; gap: 8px; padding: 6px 4px 6px 10px; border-radius: 10px; background: var(--surface-2); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { font-size: 12.5px; font-weight: 600; }
  .id { font-size: 10.5px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chip { flex: none; font-size: 10.5px; padding: 2px 8px; border-radius: 999px; background: var(--surface-2); color: var(--text-muted); white-space: nowrap; }
  .chip.completed { color: var(--ok); background: color-mix(in srgb, var(--ok) 14%, transparent); }
  .chip.failed { color: var(--danger); background: color-mix(in srgb, var(--danger) 14%, transparent); }
  .chip.inProgress { color: var(--accent); background: var(--accent-soft); }
  .x { flex: none; width: 24px; height: 24px; padding: 0; font-size: 10px; display: grid; place-items: center; }
</style>
