<script lang="ts">
  // What changed since a saved snapshot (`fft-sovd diff FILE`): software
  // version, data values, faults and offered collections.
  import type { DiffItem, SnapshotDiff } from "../lib/api";
  import { valueText } from "../lib/api";

  let { diff, file, onclose }: { diff: SnapshotDiff; file: string; onclose: () => void } = $props();

  const count = $derived(
    (diff.swVersion ? 1 : 0) + diff.data.length + diff.faults.length + diff.offers.length,
  );

  function when(iso: string): string {
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
  }

  function show(v: unknown): string {
    return v === null || v === undefined ? "–" : valueText(v);
  }

  /** For a changed fault: only the fields that changed. */
  function faultChange(i: DiffItem): string {
    const a = (i.before ?? {}) as Record<string, unknown>;
    const b = (i.after ?? {}) as Record<string, unknown>;
    return [...new Set([...Object.keys(a), ...Object.keys(b)])]
      .filter((k) => JSON.stringify(a[k]) !== JSON.stringify(b[k]))
      .map((k) => `${k}: ${show(a[k])} → ${show(b[k])}`)
      .join("; ");
  }

  const SIGN = { added: "+", removed: "−", changed: "~" } as const;
</script>

<div class="card diff">
  <div class="head">
    <div>
      <h2>Changes since {when(diff.takenAt[0])}</h2>
      <p class="muted small mono" title={file}>{file.split(/[\\/]/).pop()}{diff.entity[0] !== diff.entity[1] ? ` · ${diff.entity[0]}` : ""}</p>
    </div>
    <span class="count" class:none={count === 0}>{count === 0 ? "No differences" : `${count} ${count === 1 ? "difference" : "differences"}`}</span>
    <button class="mini icon" onclick={onclose} aria-label="Close comparison" title="Close">✕</button>
  </div>
  {#if count}
    <ul>
      {#if diff.swVersion}
        <li class="changed"><span class="sign">~</span><span class="what">Software</span>
          <span class="mono">{diff.swVersion[0] ?? "unknown"} → <b>{diff.swVersion[1] ?? "unknown"}</b></span></li>
      {/if}
      {#each diff.data as i}
        <li class={i.change}><span class="sign">{SIGN[i.change]}</span><span class="what">{i.name ?? i.id}</span>
          <span class="mono">{i.change === "changed" ? `${show(i.before)} → ` : ""}<b>{show(i.change === "removed" ? i.before : i.after)}</b></span></li>
      {/each}
      {#each diff.faults as i}
        <li class="{i.change} fault"><span class="sign">{SIGN[i.change]}</span>
          <span class="what">Fault <span class="mono">{i.id}</span>{i.name ? ` ${i.name}` : ""}</span>
          <span class="mono small">{i.change === "added" ? "new" : i.change === "removed" ? "cleared" : faultChange(i)}</span></li>
      {/each}
      {#each diff.offers as i}
        <li class={i.change}><span class="sign">{SIGN[i.change]}</span><span class="what">Offers <span class="mono">{i.id}</span></span>
          <span class="small">{i.change === "added" ? "now offered" : "no longer offered"}</span></li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .diff { padding: 16px 20px; display: flex; flex-direction: column; gap: 10px; }
  .head { display: flex; align-items: center; gap: 12px; }
  .head > div { flex: 1; min-width: 0; }
  h2 { margin: 0; }
  .small { font-size: 12px; margin: 2px 0 0; }
  .count { font-size: 12px; font-weight: 600; padding: 3px 10px; border-radius: 999px; background: var(--accent-soft); color: var(--accent); white-space: nowrap; }
  .count.none { background: color-mix(in srgb, var(--ok) 14%, transparent); color: var(--ok); }
  .mini.icon { width: 26px; height: 26px; padding: 0; font-size: 11px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 3px; }
  li { display: grid; grid-template-columns: 16px minmax(120px, 34%) minmax(0, 1fr); gap: 8px; align-items: baseline; padding: 5px 10px; border-radius: 9px; background: var(--surface-2); font-size: 12.5px; }
  .sign { font-weight: 700; font-family: var(--mono); }
  .added .sign { color: var(--ok); }
  .removed .sign { color: var(--danger); }
  .changed .sign { color: var(--accent); }
  .fault.added .sign { color: var(--danger); }
  .fault.removed .sign { color: var(--ok); }
  .what { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .mono { word-break: break-word; }
</style>
