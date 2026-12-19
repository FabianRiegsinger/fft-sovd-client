<script lang="ts">
  // A bearer token input. Tokens saved to the macOS Keychain / Linux keyring
  // come back as a reference (keyring:...), shown as a badge instead of text.
  let { value = $bindable(), placeholder = "none" }: { value: string | null | undefined; placeholder?: string } = $props();

  let show = $state(false);
  const store = navigator.platform.startsWith("Mac")
    ? "Keychain"
    : navigator.platform.startsWith("Win")
      ? "Credential Manager"
      : "keyring";
  const stored = $derived(typeof value === "string" && value.startsWith("keyring:"));
</script>

<div class="inline">
  {#if stored}
    <span class="stored" title="Stored in the {store} as {value}">🔒 Stored</span>
    <button type="button" class="mini" title="Enter a new token" onclick={() => (value = "")}>Change</button>
    <button type="button" class="mini" title="Remove the token" aria-label="Remove the token" onclick={() => (value = null)}>✕</button>
  {:else}
    <input type={show ? "text" : "password"} bind:value {placeholder} autocomplete="off" spellcheck="false" />
    <button type="button" class="mini" onclick={() => (show = !show)}>{show ? "Hide" : "Show"}</button>
  {/if}
</div>

<style>
  .inline { display: flex; gap: 6px; align-items: center; min-width: 0; }
  .inline input { flex: 1 1 0; min-width: 0; }
  .stored { flex: 1 1 0; min-width: 0; font-size: 12.5px; padding: 6px 10px; border-radius: 10px;
    background: color-mix(in srgb, var(--ok) 14%, transparent); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
