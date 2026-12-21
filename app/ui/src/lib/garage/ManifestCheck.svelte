<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import {
    commands,
    type ManifestIndex,
    type ManifestView_Serialize as ManifestView
  } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';

  let { carId }: { carId: string } = $props();
  let picker: HTMLInputElement;
  let variant = $state('');
  let busy = $state(false);
  let result = $state<ManifestView | null>(null);
  let index = $state<ManifestIndex | null>(null);
  let error = $state('');

  function clear() {
    result = null;
    index = null;
    error = '';
  }

  async function check() {
    const file = picker.files?.[0];
    if (!file) return;
    picker.value = '';
    result = null;
    error = '';
    if (file.size > 2 * 1024 * 1024 || file.name.toLowerCase() !== 'metainfo2.txt') {
      error = 'mst2_header';
      return;
    }
    busy = true;
    try {
      const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
      const response = await commands.inspectMst2(carId, bytes, variant, index?.sha256 ?? null);
      if (response.status === 'error') error = response.error.code;
      else if (response.data.index) index = response.data.index;
      else result = response.data.firmware;
    } catch {
      error = 'mst2_header';
    } finally {
      busy = false;
    }
  }
</script>

<details>
  <summary>{m['manifest.title']()}</summary>
  <div class="check">
    <p>{m['manifest.hint']()}</p>
    <TextField
      label={m['manifest.variant']()}
      hint={m['manifest.variant_hint']()}
      bind:value={variant}
      inputmode="numeric"
      maxlength={10}
      disabled={busy}
      oninput={clear}
    />
    {#if index}
      <Alert title={m['manifest.index']()}>
        {m['manifest.child_hint']()}
        {#each Object.entries(index.folders) as [id, folder] (id)}
          <p><code>{id} · {folder}</code></p>
        {/each}
      </Alert>
      <Button size="sm" variant="ghost" onclick={clear} disabled={busy}>
        {m['manifest.reset']()}
      </Button>
    {/if}
    <input hidden type="file" accept=".txt" bind:this={picker} onchange={() => void check()} />
    <Button
      size="sm"
      loading={busy}
      onclick={() => {
        picker.click();
      }}
    >
      {index ? m['manifest.child']() : m['manifest.select']()}
    </Button>
    {#if error}
      <Alert tone="warning" title={errorMessage(error)} />
    {:else if result}
      <strong>{result.release} · {result.mu}</strong>
      <p>{[result.vendor, ...result.regions].filter(Boolean).join(' · ')}</p>
      <p>{m['manifest.variants']()} · {result.variants.join(', ') || m['garage.unknown']()}</p>
      <p>
        {m['manifest.trains']()} · {result.supported_trains.join(', ') || m['manifest.absent']()}
      </p>
      <p>{m['manifest.digest']()} · <code>{result.sha256}</code></p>
      {#if result.observed}
        <p>{m['manifest.seen']()}</p>
      {/if}
      <Alert
        tone={result.conflict ? 'warning' : 'info'}
        title={result.conflict
          ? m[`manifest.${result.conflict}`]()
          : result.transition
            ? m[`availability.${result.transition}`]()
            : result.listed
              ? m['availability.no_path']()
              : m['manifest.unknown']()}
      >
        {m['manifest.limit']()}
      </Alert>
    {/if}
  </div>
</details>

<style>
  summary {
    cursor: pointer;
  }
  .check {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2);
    padding-block: var(--space-2);
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
  }
  code {
    font-family: var(--font-mono);
  }
</style>
