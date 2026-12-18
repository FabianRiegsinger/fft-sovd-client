<script lang="ts">
  // Placeholder: the flashing flow (upload package, prepare, execute, progress)
  // is built on its own branch and replaces this view.
</script>

<header>
  <h1>Flash</h1>
  <p class="muted">Software updates over SOVD. Coming next.</p>
</header>

<div class="card empty">
  <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M13 2 4 14h7l-1 8 9-12h-7z" /></svg>
  <p>Pick a component, choose an update package and follow its progress here.</p>
</div>

<style>
  header { margin-bottom: 24px; }
  header p { margin: 6px 0 0; }
  .empty { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 48px; max-width: 640px; color: var(--text-muted); text-align: center; }
  svg { width: 32px; height: 32px; fill: none; stroke: var(--accent); stroke-width: 1.6; stroke-linejoin: round; }
  p { margin: 0; }
</style>
