<script lang="ts">
  // Settings sheet: Cmd+, on macOS (app menu), Ctrl+, elsewhere, or the gear.
  import { errorText } from "../lib/api";
  import { parseEntity, prefs, resetSettings, saveSettings, type Settings } from "../lib/settings.svelte";
  import TokenField from "./TokenField.svelte";

  const storeName = navigator.platform.startsWith("Mac")
    ? "macOS Keychain"
    : navigator.platform.startsWith("Win")
      ? "Windows Credential Manager"
      : "system keyring";

  let draft = $state<Settings | null>(prefs.value ? structuredClone($state.snapshot(prefs.value)) : null);
  if (draft) draft.servers ??= [];
  let error = $state<string | null>(null);
  let saving = $state(false);
  let warnings = $state<string[]>([]);
  let first = $state<HTMLInputElement | null>(null);

  $effect(() => first?.focus());

  const uploadOk = $derived(!draft || parseEntity(draft.flash.uploadTo) !== null);
  const updatesOk = $derived(!draft || !draft.flash.updatesOn.trim() || parseEntity(draft.flash.updatesOn) !== null);
  const valid = $derived(uploadOk && updatesOk);

  function close() {
    prefs.open = false;
  }

  async function save(e?: SubmitEvent) {
    e?.preventDefault();
    if (!draft || !valid) return;
    saving = true;
    error = null;
    try {
      const s = $state.snapshot(draft) as Settings;
      s.connection.token = s.connection.token?.trim() ? s.connection.token.trim() : null;
      // Blank fields fall back to the general settings.
      s.servers = s.servers
        .filter((p) => p.name.trim() && p.url.trim())
        .map((p) => ({
          name: p.name.trim(),
          url: p.url.trim(),
          token: p.token?.trim() || null,
          uploadTo: p.uploadTo?.trim() || null,
          updatesOn: p.updatesOn === undefined || p.updatesOn === null || p.updatesOn.trim() === "" ? null : p.updatesOn.trim(),
        }));
      warnings = await saveSettings(s);
      // Show what stayed in plain text; the next Save closes.
      if (warnings.length > 0) draft = structuredClone($state.snapshot(prefs.value!));
      else close();
    } catch (err) {
      error = errorText(err);
    } finally {
      saving = false;
    }
  }

  async function reset() {
    try {
      draft = structuredClone(await resetSettings());
    } catch (err) {
      error = errorText(err);
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") close();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="sheet glass" role="dialog" aria-modal="true" aria-labelledby="settings-title">
  <form onsubmit={save}>
    <header>
      <h2 id="settings-title">Settings</h2>
      <button type="button" class="x" aria-label="Close" onclick={close}>✕</button>
    </header>

    {#if draft}
      <div class="body">
        <section>
          <h3>Connection</h3>
          <label class="field">
            <span>Server URL</span>
            <input bind:this={first} bind:value={draft.connection.url} spellcheck="false" placeholder="http://127.0.0.1:7690/sovd" />
            <small>Server root; the SOVD version is discovered. Also the CLI's default <code>--url</code>.</small>
          </label>
          <label class="check"><input type="checkbox" bind:checked={draft.connection.autoConnect} /> Connect on launch</label>
          <label class="check"><input type="checkbox" bind:checked={draft.connection.rememberLastUrl} /> Remember the last server I connected to</label>
          <div class="row">
            <label class="field small">
              <span>Timeout (s)</span>
              <input type="number" min="1" max="600" bind:value={draft.connection.timeoutSecs} />
            </label>
            <label class="field grow">
              <span>Bearer token</span>
              <TokenField bind:value={draft.connection.token} />
            </label>
          </div>
          <label class="check"><input type="checkbox" bind:checked={draft.connection.keyring} /> Keep tokens in the {storeName}</label>
          <small class="note">
            {#if draft.connection.keyring}Tokens move out of the settings file when you save; the CLI reads them from the same place.{:else}Tokens are stored in plain text in the settings file.{/if}
            Changes apply to the next connect.
          </small>
          {#each warnings as w}<small class="note warn">{w}</small>{/each}
          <details class="tls">
            <summary>TLS certificates</summary>
            <label class="field">
              <span>CA certificate (PEM file)</span>
              <input bind:value={draft.connection.caCert} spellcheck="false" placeholder="trust the usual public CAs" />
            </label>
            <label class="check"><input type="checkbox" bind:checked={draft.connection.customCaOnly} /> Trust only this CA</label>
            <label class="field">
              <span>Client certificate (PEM, for mutual TLS)</span>
              <input bind:value={draft.connection.clientCert} spellcheck="false" placeholder="none" />
            </label>
            <label class="field">
              <span>Client key (PEM)</span>
              <input bind:value={draft.connection.clientKey} spellcheck="false" placeholder="in the certificate file, or none" />
            </label>
          </details>
        </section>

        <section>
          <h3>Saved servers</h3>
          <small class="note">Shown on the connect screen; <code>fft-sovd --server NAME</code> uses the same list. Empty fields use the settings here.</small>
          {#each draft.servers as p, i}
            <div class="server">
              <div class="row">
                <label class="field small"><span>Name</span><input bind:value={p.name} spellcheck="false" /></label>
                <label class="field grow"><span>URL</span><input bind:value={p.url} spellcheck="false" /></label>
                <button type="button" class="mini rm" aria-label="Remove {p.name}" title="Remove" onclick={() => draft && draft.servers.splice(i, 1)}>✕</button>
              </div>
              <div class="row">
                <label class="field grow"><span>Upload to</span><input bind:value={p.uploadTo} spellcheck="false" placeholder={draft.flash.uploadTo} /></label>
                <label class="field grow"><span>Updates on</span><input bind:value={p.updatesOn} spellcheck="false" placeholder={draft.flash.updatesOn || "vehicle level"} /></label>
                <label class="field grow"><span>Token</span><TokenField bind:value={p.token} placeholder="general token" /></label>
              </div>
            </div>
          {/each}
          <div><button type="button" class="mini" onclick={() => draft && draft.servers.push({ name: `server ${draft.servers.length + 1}`, url: draft.connection.url })}>Add server</button></div>
        </section>

        <section>
          <h3>Flashing</h3>
          <div class="row">
            <label class="field grow">
              <span>Upload to</span>
              <input class:bad={!uploadOk} bind:value={draft.flash.uploadTo} spellcheck="false" placeholder="apps/update-example" />
            </label>
            <label class="field small">
              <span>Bulk-data category</span>
              <input bind:value={draft.flash.category} spellcheck="false" />
            </label>
          </div>
          <label class="field">
            <span>Updates collection on</span>
            <input class:bad={!updatesOk} bind:value={draft.flash.updatesOn} spellcheck="false" placeholder="vehicle level (empty), or e.g. apps/ota_manager" />
          </label>
          <div class="row">
            <label class="field">
              <span>Mode</span>
              <select bind:value={draft.flash.mode}>
                <option value="stepwise">Prepare, then flash</option>
                <option value="automated">Automated</option>
              </select>
            </label>
            <label class="field small">
              <span>Status poll (ms)</span>
              <input type="number" min="100" step="100" bind:value={draft.flash.pollMs} />
            </label>
            <label class="field small">
              <span>Phase timeout (s)</span>
              <input type="number" min="0" bind:value={draft.flash.phaseTimeoutSecs} title="0 = wait forever" />
            </label>
            <label class="field small">
              <span>Lost contact after (s)</span>
              <input type="number" min="5" bind:value={draft.flash.lostContactSecs}
                title="How long to keep retrying when the server stops answering" />
            </label>
          </div>
          <label class="check"><input type="checkbox" bind:checked={draft.flash.confirm} /> Ask before flashing</label>
          <label class="check"><input type="checkbox" bind:checked={draft.flash.cleanup} /> Remove the update from the server after a failed or cancelled flash</label>
          <label class="check"><input type="checkbox" bind:checked={draft.flash.checkVersion} /> Read the software version before and after</label>
          <label class="check"><input type="checkbox" bind:checked={draft.flash.requireVersionChange} /> Count a flash as failed when the version did not change</label>
          <label class="check"><input type="checkbox" bind:checked={draft.flash.validateHex} /> Check .hex packages as Intel HEX before uploading</label>
        </section>

        <section>
          <h3>Block sets</h3>
          <p class="muted note">A folder or <code>.tar.gz</code> of hex files, one per flash block. Without a pattern the
            block is the hex id in the file name: <code>BCM_0x1A.hex</code>, <code>BCM_block1A.hex</code> or the one
            hex part in <code>BCM_1A.hex</code>.</p>
          <label class="field">
            <span>Block pattern (regex on the file name)</span>
            <input bind:value={draft.flash.blockPattern} spellcheck="false" placeholder="built-in, e.g. _B(?P<block>[0-9A-F]{"{2}"})_" />
          </label>
          <div class="row">
            <label class="field grow">
              <span>Blocks that must be there</span>
              <input value={draft.flash.expectedBlocks.join(", ")} spellcheck="false" placeholder="any, or e.g. 01, 02, 03, 1A, 40"
                oninput={(e) => { if (draft) draft.flash.expectedBlocks = e.currentTarget.value.split(/[\s,]+/).filter((b) => b !== ""); }} />
            </label>
            <label class="field small">
              <span>File types</span>
              <input value={draft.flash.blockExtensions.join(", ")} spellcheck="false" placeholder="hex"
                oninput={(e) => { if (draft) draft.flash.blockExtensions = e.currentTarget.value.split(/[\s,]+/).filter((b) => b !== ""); }} />
            </label>
          </div>
          <label class="field">
            <span>Flash each block to</span>
            <input bind:value={draft.flash.blockTarget} spellcheck="false" placeholder="{'{target}'} (the ECU), or e.g. {'{target}-{block}'}" />
          </label>
        </section>

        <section>
          <h3>Activity log</h3>
          <label class="check"><input type="checkbox" bind:checked={draft.logging.enabled} /> Write the activity log (usage, flashing, profiles)</label>
          <label class="field">
            <span>Log file</span>
            <input bind:value={draft.logging.path} spellcheck="false" placeholder={prefs.defaultLogFile ?? "default location"} disabled={!draft.logging.enabled} />
          </label>
          <label class="check"><input type="checkbox" bind:checked={draft.logging.details} disabled={!draft.logging.enabled} /> Include verbose details (requests, hashes, status changes)</label>
          <label class="check"><input type="checkbox" bind:checked={draft.logging.cli} /> Also log every <code>fft-sovd</code> CLI run</label>
        </section>

        <section>
          <h3>Appearance</h3>
          <div class="segmented" role="radiogroup" aria-label="Theme">
            {#each [["system", "System"], ["light", "Light"], ["dark", "Dark"]] as [v, label]}
              <button type="button" role="radio" aria-checked={draft.appearance.theme === v} class:on={draft.appearance.theme === v}
                onclick={() => draft && (draft.appearance.theme = v as Settings["appearance"]["theme"])}>{label}</button>
            {/each}
          </div>
          <label class="check"><input type="checkbox" bind:checked={draft.appearance.showDetails} /> Show verbose details in the flash activity</label>
          <label class="check"><input type="checkbox" bind:checked={draft.appearance.autoReadValues} /> Read all data values when I select a component</label>
        </section>
      </div>
    {:else}
      <p class="muted body">Loading…</p>
    {/if}

    <footer>
      <span class="path mono" title={prefs.path ?? ""}>{prefs.path ?? ""}</span>
      {#if error}<span class="error">{error}</span>{/if}
      <button type="button" onclick={reset}>Reset to defaults</button>
      <button type="button" onclick={close}>Cancel</button>
      <button class="primary" disabled={saving || !valid}>{saving ? "Saving…" : "Save"}</button>
    </footer>
  </form>
  </div>
</div>

<style>
  .backdrop {
    position: fixed; inset: 0; z-index: 50; display: grid; place-items: center;
    background: rgb(20 14 8 / 0.28); padding: 24px;
  }
  .sheet {
    width: min(720px, 100%); max-height: 100%; display: flex; flex-direction: column;
    border-radius: 22px; background: var(--glass-strong); overflow: hidden;
  }
  form { display: contents; }
  header, footer { display: flex; align-items: center; gap: 10px; padding: 16px 20px; }
  header { justify-content: space-between; border-bottom: 1px solid var(--border); }
  footer { border-top: 1px solid var(--border); justify-content: flex-end; }
  footer button { white-space: nowrap; }
  .x { width: 30px; height: 30px; padding: 0; }
  .body { overflow: auto; padding: 6px 20px 16px; display: flex; flex-direction: column; }
  section { display: flex; flex-direction: column; gap: 10px; padding: 14px 0; border-bottom: 1px solid var(--border); }
  section:last-child { border-bottom: 0; }
  h3 { font-size: 12px; font-weight: 600; color: var(--accent); margin: 0; letter-spacing: 0; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12.5px; }
  .field > span { color: var(--text-muted); font-weight: 500; }
  .field input, .field select { height: 36px; }
  .field small, .note { color: var(--text-muted); font-size: 11.5px; }
  .row { display: flex; gap: 12px; flex-wrap: wrap; }
  .grow { flex: 1 1 220px; }
  .small { flex: 0 1 150px; }
  .check { display: flex; align-items: center; gap: 8px; font-size: 13px; cursor: pointer; }
  .check input { width: auto; height: auto; margin: 0; accent-color: var(--accent); }
  input.bad { border-color: var(--danger); }
  .mini { height: 36px; padding: 0 12px; font-size: 12px; }
  code { font-family: var(--mono); font-size: 11.5px; }
  .path { margin-right: auto; font-size: 11px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .error { color: var(--danger); font-size: 12.5px; }
  .segmented { display: flex; padding: 3px; border-radius: 999px; background: var(--surface-2); border: 1px solid var(--glass-border); max-width: 360px; }
  .segmented button { flex: 1; border: 0; height: 30px; padding: 0 12px; background: transparent; box-shadow: none; color: var(--text-muted); border-radius: 999px; }
  .segmented button.on { background: var(--glass-strong); color: var(--text); font-weight: 600; box-shadow: 0 2px 8px -2px rgb(60 40 20 / 0.2); }
  .server { display: flex; flex-direction: column; gap: 6px; padding: 10px 12px; border-radius: 12px; background: var(--surface-2); }
  .server .rm { align-self: flex-end; width: 28px; padding: 0; }
  .server .row { flex-wrap: nowrap; }
  .server .grow { flex: 1 1 0; min-width: 0; }
  .warn { color: var(--danger); }
</style>
