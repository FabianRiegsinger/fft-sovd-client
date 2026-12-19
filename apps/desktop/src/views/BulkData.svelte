<script lang="ts">
  // Files the selected entity stores (`fft-sovd bulk-data`): uploaded
  // packages, logs, calibration sets, by category. Download, upload, delete.
  import { api, errorText, formatSize, type BulkCategory, type BulkFile } from "../lib/api";
  import type { EntityRef } from "../lib/flash";

  let { entity }: { entity: EntityRef } = $props();

  let cats = $state<BulkCategory[] | null>(null);
  let loadError = $state<string | null>(null);
  let busy = $state<string | null>(null); // what is running, for the buttons
  let message = $state<{ ok: boolean; text: string } | null>(null);
  let confirmAll = $state<string | null>(null);

  const key = (e: EntityRef) => [e.kind, e.id, ...(e.sub ?? [])].join("/");
  const entityPath = $derived(`${entity.kind}s/${[entity.id, ...(entity.sub ?? [])].join("/")}`);
  let current = "";
  const total = $derived(cats?.reduce((n, c) => n + c.files.length, 0) ?? 0);

  $effect(() => {
    const e = entity;
    current = key(e);
    cats = null;
    loadError = null;
    message = null;
    confirmAll = null;
    load(e);
  });

  async function load(e: EntityRef = entity) {
    try {
      const list = await api.listBulkData(e);
      if (current === key(e)) cats = list;
    } catch (err) {
      if (current === key(e)) loadError = errorText(err);
    }
  }

  function flash(ok: boolean, text: string) {
    message = { ok, text };
    setTimeout(() => {
      if (message?.text === text) message = null;
    }, 5000);
  }

  async function download(category: string, f: BulkFile) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({ title: `Download ${f.id}`, defaultPath: f.name ?? f.id });
    if (!path) return;
    busy = `dl:${category}/${f.id}`;
    try {
      const n = await api.downloadBulkData(entity, category, f.id, path);
      flash(true, `Saved ${path.split(/[\\/]/).pop()} (${formatSize(n)})`);
    } catch (err) {
      flash(false, errorText(err));
    } finally {
      busy = null;
    }
  }

  async function remove(category: string, f: BulkFile) {
    busy = `rm:${category}/${f.id}`;
    try {
      await api.deleteBulkData(entity, category, f.id);
      const c = cats?.find((c) => c.category === category);
      if (c) c.files = c.files.filter((x) => x.id !== f.id);
    } catch (err) {
      flash(false, errorText(err));
    } finally {
      busy = null;
    }
  }

  async function removeAll(category: string) {
    confirmAll = null;
    busy = `all:${category}`;
    try {
      const r = await api.deleteBulkCategory(entity, category);
      if (r.errors.length) {
        flash(false, `${r.errors.length} not deleted: ${r.errors.map((e) => `${e.id} (${e.error.message})`).join(", ")}`);
      } else {
        flash(true, `Deleted ${r.deleted_ids.length || "every"} file${r.deleted_ids.length === 1 ? "" : "s"} in ${category}`);
      }
      await load();
    } catch (err) {
      flash(false, errorText(err));
    } finally {
      busy = null;
    }
  }

  async function upload(category: string) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({ title: `Upload into ${category}`, multiple: false, directory: false });
    if (typeof path !== "string") return;
    busy = `up:${category}`;
    try {
      const uri = await api.uploadBulkData(entity, category, path);
      flash(true, `Uploaded as ${uri}`);
      await load();
    } catch (err) {
      flash(false, errorText(err));
    } finally {
      busy = null;
    }
  }

  function when(iso?: string): string {
    if (!iso) return "";
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
  }
</script>

<div class="card">
  <div class="section-head">
    <h2>Files <span class="muted count">{cats ? total : ""}</span></h2>
    <button class="mini icon" onclick={() => load()} title="Refresh" aria-label="Refresh files">↻</button>
  </div>
  {#if loadError}
    <p class="error small">{loadError}</p>
  {:else if cats === null}
    <p class="muted small">Loading…</p>
  {:else if cats.length === 0}
    <p class="muted small">No bulk-data categories.</p>
  {:else}
    {#each cats as c (c.category)}
      <div class="cat">
        <div class="cat-head">
          <span class="cat-name">{c.category}</span>
          <span class="muted small">{c.files.length} {c.files.length === 1 ? "file" : "files"}</span>
          <span class="spacer"></span>
          <button class="mini" onclick={() => upload(c.category)} disabled={busy !== null}
            title="fft-sovd bulk-data upload FILE --category {c.category} --on {entityPath}">
            {busy === `up:${c.category}` ? "Uploading…" : "Upload…"}
          </button>
          {#if c.files.length}
            {#if confirmAll === c.category}
              <button class="mini danger" onclick={() => removeAll(c.category)}>Delete {c.files.length}?</button>
              <button class="mini" onclick={() => (confirmAll = null)}>Cancel</button>
            {:else}
              <button class="mini" onclick={() => (confirmAll = c.category)} disabled={busy !== null}
                title="fft-sovd bulk-data delete {c.category} --all --on {entityPath}">Delete all</button>
            {/if}
          {/if}
        </div>
        {#if c.error}
          <p class="error small">{c.error}</p>
        {:else if c.files.length}
          <ul>
            {#each c.files as f (f.id)}
              <li>
                <span class="text">
                  <span class="name">{f.name ?? f.id}</span>
                  <span class="meta mono" title={f.hash ? `${f.hash_algorithm ?? "hash"} ${f.hash}` : undefined}>
                    {[f.name && f.name !== f.id ? f.id : null, f.size !== undefined ? formatSize(f.size) : null, when(f.creation_date), f.mimetype]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </span>
                <button class="mini" onclick={() => download(c.category, f)} disabled={busy !== null}
                  title="fft-sovd bulk-data download {c.category} {f.id}">
                  {busy === `dl:${c.category}/${f.id}` ? "Saving…" : "Download"}
                </button>
                <button class="x" aria-label="Delete {f.id}" title="Delete" onclick={() => remove(c.category, f)} disabled={busy !== null}>✕</button>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {/each}
  {/if}
  {#if message}<p class="small msg" class:ok={message.ok} class:error={!message.ok}>{message.text}</p>{/if}
</div>

<style>
  .card { padding: 14px 16px; display: flex; flex-direction: column; gap: 10px; }
  .section-head { display: flex; justify-content: space-between; align-items: center; }
  .count { font-weight: 500; font-size: 13px; margin-left: 4px; }
  .small { font-size: 12.5px; margin: 0; }
  .mini { height: 26px; padding: 0 10px; font-size: 11.5px; white-space: nowrap; }
  .mini.icon { width: 26px; padding: 0; }
  .mini.danger { color: var(--danger); }
  .cat { display: flex; flex-direction: column; gap: 6px; }
  .cat-head { display: flex; align-items: center; gap: 8px; }
  .cat-name { font-weight: 600; font-size: 13px; }
  .spacer { flex: 1; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-height: 240px; overflow: auto; }
  li { display: flex; align-items: center; gap: 8px; padding: 6px 6px 6px 12px; border-radius: 10px; background: var(--surface-2); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { font-size: 12.5px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { font-size: 10.5px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { flex: none; width: 24px; height: 24px; padding: 0; font-size: 10px; display: grid; place-items: center; }
  .msg.ok { color: var(--ok); }
  .error { color: var(--danger); }
</style>
