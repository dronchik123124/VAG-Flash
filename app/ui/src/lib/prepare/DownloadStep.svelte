<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import BrowserImportPanel from '#lib/library/BrowserImportPanel.svelte';
  import { browserImport } from '#lib/library/browserImport.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Download from '@lucide/svelte/icons/download';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import Square from '@lucide/svelte/icons/square-x';
  import { phaseLabel } from './labels.ts';
  import { fileKey, prepare, type PendingFile } from './prepare.svelte.ts';

  const job = $derived(prepare.job);
  const size = (bytes: number) => formatBytes(bytes, i18n.current);

  const files = $derived(
    job
      ? job.recipe.packages.flatMap((p) =>
          p.files.map((f) => ({
            key: fileKey(p.id, f.name),
            package: p.id,
            name: f.name,
            size: f.size,
            record: job.files.find((r) => r.package === p.id && r.name === f.name) ?? null
          }))
        )
      : []
  );

  async function importFile(item: PendingFile, source: string, chooseOnly = false) {
    const id = job?.id;
    const ok = await browserImport.start({
      packageId: item.package,
      fileName: item.file,
      sourceId: source,
      chooseOnly,
      jobId: job?.id,
      size: item.size
    });
    if (ok && id === prepare.job?.id) {
      browserImport.dismiss();
      await prepare.refreshFiles();
    }
  }
</script>

<div class="download">
  <ul class="files">
    {#each files as file (file.key)}
      {@const event = prepare.progress[file.key]}
      <li>
        <div class="head">
          <span class="name mono">{file.name}</span>
          {#if file.record}
            <Badge tone={file.record.verified ? 'success' : 'warning'}>
              {file.record.verified ? m['prepare.file_verified']() : m['prepare.file_unverified']()}
            </Badge>
          {:else if event}
            <Badge>{phaseLabel(event.phase)}</Badge>
          {/if}
        </div>
        {#if !file.record && event && event.phase !== 'done'}
          <ProgressBar
            label={phaseLabel(event.phase)}
            value={event.total ? event.done : undefined}
            max={event.total ?? undefined}
            valueText={event.total
              ? m['prepare.file_progress']({ done: size(event.done), total: size(event.total) })
              : size(event.done)}
          />
        {:else if !file.record}
          <span class="muted">
            {file.size === null ? m['prepare.size_unknown']() : size(file.size)}
          </span>
        {/if}
      </li>
    {/each}
  </ul>

  {#if prepare.pending.length > 0}
    <Alert tone="warning" title={m['prepare.pending_title']()}>
      {#if prepare.pending.some( (item) => item.browser.some((s) => !s.source.startsWith('local_')) )}<p>
          {m['prepare.pending_body']()}
        </p>{/if}
      {#if prepare.pending.some((item) => item.browser.some((s) => s.source === 'local_mh2p_rsdb'))}
        <p>{m['prepare.mh2p_radio']()}</p>
      {/if}
      {#if prepare.pending.some((item) => item.browser.some((s) => s.source === 'mibsolution'))}
        {#if job?.recipe.firmware_target}
          <p>{m['prepare.recipe_target_build']({ build: job.recipe.firmware_target })}</p>
        {/if}
        <p>{m['prepare.firmware_import']()}</p>
      {/if}
    </Alert>
    <ul class="files">
      {#each prepare.pending as item (fileKey(item.package, item.file))}
        {@const first = item.browser[0]}
        <li>
          <span class="name mono">{item.file}</span>
          {#if item.error}
            <span class="error">{errorMessage(item.error.code, item.error.params)}</span>
          {/if}
          <div class="actions">
            {#if first && !first.source.startsWith('local_')}
              <Button
                size="sm"
                disabled={browserImport.running}
                onclick={() => void importFile(item, first.source, true)}
              >
                {m['library.import_choose_file']()}
              </Button>
            {/if}
            {#each item.browser as source (source.source)}
              <Button
                size="sm"
                icon={ExternalLink}
                disabled={browserImport.running}
                onclick={() => void importFile(item, source.source)}
              >
                {source.source.startsWith('local_')
                  ? m['library.import_choose_file']()
                  : m['prepare.pending_open']({
                      source:
                        source.source === 'mibsolution'
                          ? 'MIB Solution'
                          : source.source === 'mibvault'
                            ? 'MIB Vault'
                            : source.source
                    })}
              </Button>
            {/each}
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if browserImport.view}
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

  <div class="actions">
    {#if prepare.downloading}
      <Button icon={Square} onclick={() => void prepare.cancel()}>{m['common.cancel']()}</Button>
    {:else}
      <Button
        variant="primary"
        disabled={browserImport.running}
        icon={Download}
        onclick={() => void prepare.download()}
      >
        {prepare.downloaded ? m['prepare.download_again']() : m['prepare.download_start']()}
      </Button>
    {/if}
  </div>
</div>

<style>
  .download {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .files {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
  }

  .head,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .name {
    font-weight: var(--weight-medium);
    word-break: break-all;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  p {
    margin: 0;
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .error {
    color: var(--color-danger-text);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
