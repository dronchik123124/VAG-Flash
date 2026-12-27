<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { formatBytes, formatDuration } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import BrowserImportPanel from '#lib/library/BrowserImportPanel.svelte';
  import { browserImport } from '#lib/library/browserImport.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ArrowRight from '@lucide/svelte/icons/arrow-right';
  import Download from '@lucide/svelte/icons/download';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import Square from '@lucide/svelte/icons/square-x';
  import { phaseLabel } from './labels.ts';
  import { onDestroy } from 'svelte';
  import { fileKey, prepare, type PendingFile } from './prepare.svelte.ts';

  const job = $derived(prepare.job);
  const size = (bytes: number) => formatBytes(bytes, i18n.current);
  /** The running or last import is this job's own. */
  const ownImport = $derived(browserImport.jobId === (job?.id ?? null));
  // The page can be left while a download is checked; a browser import
  // started after that would run for a job nobody looks at.
  let alive = true;
  onDestroy(() => {
    alive = false;
  });

  let method = $state<Partial<Record<string, string>>>({});
  let active = $state<string | null>(null);

  const files = $derived(
    job
      ? job.recipe.packages.flatMap((p) =>
          p.files.map((f) => ({
            key: fileKey(p.id, f.name),
            package: p.id,
            name: f.name,
            version: p.version,
            size: f.size,
            // The catalog gives the firmware archive only as rounded text.
            about: p.kind === 'firmware' ? (job.recipe.firmware_size ?? null) : null,
            record: job.files.find((r) => r.package === p.id && r.name === f.name) ?? null
          }))
        )
      : []
  );

  async function download() {
    const id = job?.id;
    await prepare.download();
    if (!alive) return;
    const first = prepare.pending[0];
    const source = first?.browser[0]?.source;
    if (
      id === prepare.job?.id &&
      first &&
      source &&
      !first.error &&
      !prepare.error &&
      !source.startsWith('local_')
    )
      await importFile(first, source);
  }

  async function importFile(
    item: Pick<PendingFile, 'package' | 'file' | 'size'>,
    source: string,
    chooseOnly = false
  ) {
    const id = job?.id;
    const key = fileKey(item.package, item.file);
    active = key;
    method[key] = chooseOnly || source.startsWith('local_') ? '' : source;
    const ok = await browserImport.start({
      packageId: item.package,
      fileName: item.file,
      sourceId: source,
      chooseOnly,
      jobId: job?.id,
      size: item.size
    });
    if (ok && browserImport.view?.fallback && method[key]) method[key] = 'mibvault';
    active = null;
    if (!ok) method[key] = undefined;
    if (job && job.id === id && (ok || browserImport.error))
      prepare.deliveryResult(job, item.package, ok ? undefined : browserImport.error?.code);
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
      {@const delivery = method[file.key]}
      <li>
        <div class="head">
          <span class="name mono">
            {file.name} · {file.version === 'import' ? job?.recipe.firmware_target : file.version}
          </span>
          {#if file.record}
            <Badge tone={file.record.verified ? 'success' : 'warning'}>
              {file.record.verified ? m['prepare.file_verified']() : m['prepare.file_unverified']()}
            </Badge>
          {:else if event && prepare.downloading}
            <Badge>{event.source} · {phaseLabel(event.phase)}</Badge>
          {/if}
        </div>
        {#if active === file.key || file.record}
          <span class="muted">
            {#if delivery === ''}
              {m['prepare.delivery_local']()}
            {:else if delivery}
              {m['prepare.delivery_browser']({
                source: active === file.key && browserImport.view?.fallback ? 'mibvault' : delivery
              })}
            {:else if event?.source}
              {m['prepare.delivery_auto']({ source: event.source })}
            {:else}
              {m['prepare.delivery_cache']()}
            {/if}
            {#if file.record}
              · {size(file.record.size)}{/if}
          </span>
        {/if}
        {#if !file.record && prepare.downloading && event && event.phase !== 'done'}
          {@const rate = prepare.rates[file.key] ?? 0}
          {#if rate > 0 && !prepare.paused}
            <span class="muted">
              {m['prepare.speed']({ rate: size(Math.round(rate)) })}
              {#if event.total && event.total > event.done}
                · {m['prepare.eta']({
                  time: formatDuration((event.total - event.done) / rate, i18n.current)
                })}{/if}
            </span>
          {/if}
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
            {file.size !== null
              ? size(file.size)
              : file.about
                ? m['prepare.mirror_size']({ size: file.about })
                : m['prepare.size_unknown']()}
          </span>
        {/if}
        {#if !file.record && !prepare.downloading && !prepare.pending.some((item) => fileKey(item.package, item.file) === file.key)}
          <Button
            size="sm"
            disabled={browserImport.running}
            onclick={() =>
              void importFile(
                { package: file.package, file: file.name, size: file.size },
                '',
                true
              )}
          >
            {m['library.import_choose_file']()}
          </Button>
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
          <!-- While an import runs, its panel below holds the only controls. -->
          {#if !browserImport.running}<div class="actions">
              {#if !first?.source.startsWith('local_')}
                <Button size="sm" onclick={() => void importFile(item, first?.source ?? '', true)}>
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
            </div>{/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if browserImport.running && !ownImport}
    <p class="muted">{m['prepare.import_elsewhere']()}</p>
  {/if}
  {#if ownImport && browserImport.view && active && method[active] && browserImport.view.phase === 'waiting'}
    <p class="muted">{m['prepare.delivery_resume']()}</p>
  {/if}
  {#if ownImport && browserImport.view}
    <BrowserImportPanel
      view={browserImport.view}
      error={browserImport.error}
      running={browserImport.running}
      onchoose={() => {
        if (active) method[active] = '';
        void browserImport.chooseFile();
      }}
      oncancel={() => void browserImport.cancel()}
      onconfirm={(accept: boolean) => void browserImport.confirm(accept)}
      ondismiss={() => {
        browserImport.dismiss();
      }}
    />
  {/if}

  <div class="actions">
    {#if prepare.downloading}
      <Button onclick={() => void prepare.togglePause()}>
        {prepare.paused ? m['prepare.resume_transfer']() : m['prepare.pause']()}
      </Button>
      <Button icon={Square} onclick={() => void prepare.cancel()}>{m['common.cancel']()}</Button>
    {:else}
      {#if files.length > 0 && files.every((f) => f.record)}
        <Button
          variant="primary"
          icon={ArrowRight}
          disabled={browserImport.running}
          onclick={() => void prepare.goTo('drives')}
        >
          {m['prepare.to_drives']()}
        </Button>
      {/if}
      <Button
        variant={files.length > 0 && files.every((f) => f.record) ? 'ghost' : 'primary'}
        disabled={browserImport.running}
        icon={Download}
        onclick={() => void download()}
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
