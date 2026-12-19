<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import type { IpcError } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Check from '@lucide/svelte/icons/check';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import type { ImportView, Rejected } from './browserImport.ts';

  interface Props {
    view: ImportView;
    error?: IpcError | null;
    running: boolean;
    onchoose: () => void;
    oncancel: () => void;
    onconfirm: (accept: boolean) => void;
    ondismiss: () => void;
  }

  let { view, error = null, running, onchoose, oncancel, onconfirm, ondismiss }: Props = $props();

  const size = (bytes: number) => formatBytes(bytes, i18n.current);

  const waitingText = $derived(
    view.size === null
      ? m['library.import_waiting_unknown_size']({ name: view.file })
      : m['library.import_waiting']({ name: view.file, size: size(view.size) })
  );

  function rejectedText(r: Rejected): string {
    switch (r.reason.kind) {
      case 'wrong_size':
        return m['library.import_rejected_size']({
          name: r.name,
          actual: size(r.reason.actual),
          expected: size(r.reason.expected)
        });
      case 'wrong_hash':
        return m['library.import_rejected_hash']({ name: r.name });
      case 'empty':
        return m['library.import_rejected_empty']({ name: r.name });
      case 'declined':
        return m['library.import_rejected_declined']({ name: r.name });
    }
  }

  const waiting = $derived(view.phase === 'waiting' || view.phase === 'downloading');
</script>

<section
  aria-labelledby="import-title"
  aria-busy={view.phase === 'checking' || view.phase === 'inspecting'}
>
  <h2 id="import-title">
    {view.local ? m['library.import_title_local']() : m['library.import_title']()}
  </h2>

  {#if view.fallback && waiting}
    <Alert tone="info" title={m['library.import_fallback']()} />
  {/if}
  {#if view.phase === 'inspecting'}
    <p role="status">{m['library.import_inspecting']()}</p>
  {:else if view.phase === 'done' && view.result}
    {#if view.result.verified}
      <Alert tone="success" title={m['library.import_done']({ name: view.result.file })} />
    {:else}
      <Alert
        tone="warning"
        title={m['library.import_done_unverified']({ name: view.result.file })}
      />
    {/if}
    <div class="actions">
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
    </div>
  {:else if view.phase === 'failed'}
    <Alert tone="danger" title={errorMessage(error?.code ?? 'unknown', error?.params ?? {})} />
    <div class="actions">
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
    </div>
  {:else if view.phase === 'confirm' && view.candidate}
    <Alert tone="warning" title={m['library.import_confirm_title']()}>
      <p>
        {m['library.import_confirm_body']({
          name: view.candidate.name,
          size: size(view.candidate.size)
        })}
      </p>
      <span class="label">{m['library.import_sha256']()}</span>
      <CodeText value={view.candidate.sha256} />
    </Alert>
    <div class="actions">
      <Button
        variant="primary"
        icon={Check}
        onclick={() => {
          onconfirm(true);
        }}
      >
        {m['library.import_use_file']()}
      </Button>
      <Button
        variant="secondary"
        onclick={() => {
          onconfirm(false);
        }}
      >
        {m['library.import_keep_waiting']()}
      </Button>
      <Button variant="ghost" onclick={oncancel}>{m['common.cancel']()}</Button>
    </div>
  {:else}
    {#if view.phase === 'checking'}
      <ProgressBar
        label={m['library.import_checking']({ name: view.checkingName })}
        value={view.total > 0 ? view.done : undefined}
        max={view.total > 0 ? view.total : undefined}
        valueText={m['library.import_progress']({
          done: size(view.done),
          total: size(view.total)
        })}
      />
    {:else}
      <p class="status" role="status">{waitingText}</p>
      <p class="muted">{m['library.import_hint']()}</p>
      {#if view.phase === 'downloading'}
        <p class="muted">{m['library.import_downloading']({ size: size(view.downloaded) })}</p>
      {/if}
    {/if}
    {#if view.rejected && waiting}
      <Alert tone="warning" title={rejectedText(view.rejected)} />
    {/if}
    {#if error}
      <Alert tone="danger" title={errorMessage(error.code, error.params)} />
    {/if}
    <div class="actions">
      <Button
        variant="secondary"
        icon={FolderOpen}
        disabled={!running || view.phase === 'checking'}
        onclick={onchoose}
      >
        {m['library.import_choose_file']()}
      </Button>
      <Button variant="ghost" disabled={!running} onclick={oncancel}>
        {m['common.cancel']()}
      </Button>
    </div>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  p {
    margin: 0;
  }

  .status {
    font-weight: var(--weight-medium);
  }

  .label {
    display: block;
    margin-top: var(--space-2);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    color: var(--color-text-muted);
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
</style>
