<script lang="ts">
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import type { CacheInfo } from './cache.svelte.ts';

  interface Props {
    info: CacheInfo | null;
    busy?: boolean;
    onchoose: () => void;
    ondefault: () => void;
    onclear: () => void;
  }

  let { info, busy = false, onchoose, ondefault, onclear }: Props = $props();

  let confirming = $state(false);

  const size = (bytes: number) => formatBytes(bytes, i18n.current);

  function clear() {
    confirming = false;
    onclear();
  }
</script>

<section aria-labelledby="cache">
  <h2 id="cache">{m['settings.cache']()}</h2>

  <div class="block">
    <span class="label">{m['settings.cache_folder']()}</span>
    {#if info}
      <p class="path">
        <span class="mono">{info.path}</span>
        {#if info.is_default}
          <span class="muted">({m['settings.cache_default']()})</span>
        {/if}
      </p>
    {/if}
    <p class="muted">{m['settings.cache_folder_hint']()}</p>
    <div class="actions">
      <Button icon={FolderOpen} disabled={busy} onclick={onchoose}>
        {m['settings.cache_change']()}
      </Button>
      {#if info && !info.is_default}
        <Button variant="ghost" icon={RotateCcw} disabled={busy} onclick={ondefault}>
          {m['settings.cache_use_default']()}
        </Button>
      {/if}
    </div>
  </div>

  <div class="block">
    <span class="label">{m['settings.cache_size']()}</span>
    {#if info}
      <dl>
        <dt>{m['settings.cache_used']()}</dt>
        <dd>{size(info.used)}</dd>
        <dt>{m['settings.cache_files']()}</dt>
        <dd>{info.files}</dd>
        {#if info.partial > 0}
          <dt>{m['settings.cache_partial']()}</dt>
          <dd>{size(info.partial)}</dd>
        {/if}
        <dt>{m['settings.cache_free']()}</dt>
        <dd>{info.free === null ? m['settings.cache_free_unknown']() : size(info.free)}</dd>
      </dl>
    {/if}
    <div class="actions">
      <Button
        variant="danger"
        icon={Trash2}
        disabled={busy || !info || info.used === 0}
        onclick={() => (confirming = true)}
      >
        {m['settings.cache_clear']()}
      </Button>
    </div>
  </div>
</section>

<Dialog
  open={confirming}
  title={m['settings.cache_clear_title']()}
  description={m['settings.cache_clear_description']({ size: size(info?.used ?? 0) })}
  onclose={() => (confirming = false)}
>
  {#snippet actions()}
    <Button variant="ghost" onclick={() => (confirming = false)}>{m['common.cancel']()}</Button>
    <Button variant="danger" icon={Trash2} onclick={clear}>
      {m['settings.cache_clear_confirm']()}
    </Button>
  {/snippet}
</Dialog>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding-bottom: var(--space-6);
    border-bottom: thin solid var(--color-border-subtle);
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .label {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  .path {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    overflow-wrap: anywhere;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-4);
    margin: 0;
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    margin: 0;
    font-weight: var(--weight-medium);
  }
</style>
