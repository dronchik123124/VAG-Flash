<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import EmptyState from '#lib/components/EmptyState.svelte';
  import RadioBuilder from '#lib/library/RadioBuilder.svelte';
  import LogoPicker from '#lib/prepare/LogoPicker.svelte';
  import Page from '#lib/components/Page.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import { browserImport } from '#lib/library/browserImport.svelte.ts';
  import BrowserImportPanel from '#lib/library/BrowserImportPanel.svelte';
  import { library } from '#lib/library/library.svelte.ts';
  import {
    outcomeMessage,
    progressValue,
    stageLabel,
    summary,
    toRows
  } from '#lib/library/library.ts';
  import LibraryTable from '#lib/library/LibraryTable.svelte';
  import { m } from '#lib/paraglide/messages.js';
  import Icon from '@lucide/svelte/icons/package';
  import { onMount } from 'svelte';

  onMount(() => {
    void library.load();
  });

  // A finished browser import adds a package, so the list is read again.
  $effect(() => {
    if (browserImport.view?.phase === 'done') void library.load();
  });

  const rows = $derived(library.info ? toRows(library.info, i18n.current) : []);
  const totals = $derived(library.info ? summary(library.info, i18n.current) : null);

  function nameOf(id: string): string {
    return rows.find((r) => r.id === id)?.name ?? id;
  }

  const checkingName = $derived(library.checking ? nameOf(library.checking.id) : '');
  const result = $derived(
    library.lastCheck
      ? outcomeMessage(library.lastCheck.outcome, nameOf(library.lastCheck.id))
      : null
  );
  const progress = $derived(library.checking?.progress ?? null);
</script>

<Page title={m['nav.library']()} subtitle={m['library.subtitle']()}>
  <LogoPicker />
  <RadioBuilder />
  <!-- A finished import of a Prepare job belongs to that job's Download step. -->
  {#if browserImport.view && (browserImport.running || browserImport.jobId === null)}
    <BrowserImportPanel
      view={browserImport.view}
      error={browserImport.error}
      running={browserImport.running}
      onchoose={() => void browserImport.chooseFile()}
      oncancel={() => void browserImport.cancel()}
      onconfirm={(accept: boolean) => void browserImport.confirm(accept)}
      ondismiss={() => {
        browserImport.dismiss();
      }}
    />
  {/if}

  {#if library.error}
    <Alert tone="danger" title={errorMessage(library.error.code, library.error.params)} />
  {:else if library.info && totals}
    {#if library.checking}
      <section class="panel" aria-labelledby="check-title" aria-busy="true">
        <h2 id="check-title">{m['library.verify_title']({ name: checkingName })}</h2>
        <ProgressBar
          label={progress ? stageLabel(progress.stage) : m['library.stage_hashing']()}
          value={progressValue(progress)}
          max={progress && progress.total > 0 ? progress.total : undefined}
          valueText={progress
            ? m['library.import_progress']({
                done: formatBytes(progress.done, i18n.current),
                total: formatBytes(progress.total, i18n.current)
              })
            : undefined}
        />
        <div class="actions">
          <Button variant="ghost" onclick={() => void library.cancelVerify()}>
            {m['common.cancel']()}
          </Button>
        </div>
      </section>
    {/if}

    {#if result}
      <Alert tone={result.tone} title={result.title}>
        {#if result.files.length > 0}
          <ul class="files">
            {#each result.files as file (file)}
              <li class="mono">{file}</li>
            {/each}
          </ul>
        {/if}
      </Alert>
    {/if}

    {#if library.actionError}
      <Alert
        tone="danger"
        title={errorMessage(library.actionError.code, library.actionError.params)}
      />
    {/if}

    {#if rows.length === 0}
      <EmptyState icon={Icon} title={m['library.empty_title']()} body={m['library.empty_body']()} />
    {:else}
      <dl class="summary">
        <div>
          <dt>{m['library.package_count']()}</dt>
          <dd>{totals.count}</dd>
        </div>
        <div>
          <dt>{m['library.total_size']()}</dt>
          <dd>{totals.total}</dd>
        </div>
        <div>
          <dt>{m['library.free_space']()}</dt>
          <dd>{totals.free}</dd>
        </div>
        <div class="path">
          <dt>{m['library.cache_folder']()}</dt>
          <dd class="mono">{library.info.path}</dd>
        </div>
      </dl>

      <LibraryTable
        {rows}
        checkingId={library.checking?.id ?? null}
        busy={library.busy}
        onverify={(id: string) => void library.verify(id)}
        onreveal={(id: string) => void library.reveal(id)}
        ondelete={(id: string) => void library.remove(id)}
      />
    {/if}
  {/if}
</Page>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  .actions {
    display: flex;
    gap: var(--space-2);
  }

  .files {
    margin: var(--space-2) 0 0;
    padding-left: var(--space-5);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    overflow-wrap: anywhere;
  }

  .summary {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3) var(--space-8);
    margin: 0;
  }

  .summary dt {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .summary dd {
    margin: 0;
    font-weight: var(--weight-medium);
    font-variant-numeric: tabular-nums;
  }

  .path {
    min-width: 0;
  }
</style>
