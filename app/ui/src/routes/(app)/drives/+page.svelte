<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import EmptyState from '#lib/components/EmptyState.svelte';
  import Page from '#lib/components/Page.svelte';
  import Table from '#lib/components/Table.svelte';
  import { formatBytes, formatDateTime } from '#lib/drives/bytes.ts';
  import { drives, type Drive, type FormatRequest } from '#lib/drives/drives.svelte.ts';
  import FormatDialog from '#lib/drives/FormatDialog.svelte';
  import JobPanel from '#lib/drives/JobPanel.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Eraser from '@lucide/svelte/icons/eraser';
  import Gauge from '@lucide/svelte/icons/gauge';
  import Icon from '@lucide/svelte/icons/hard-drive';
  import { onMount } from 'svelte';

  let selectedId = $state<string | null>(null);
  let formatting = $state(false);
  let checkingCapacity = $state(false);
  let lastRequest = $state<FormatRequest | null>(null);

  onMount(() => {
    void drives.load();
    void garage.load();
  });

  // Keep the selection on a drive that is still connected.
  const selected = $derived<Drive | null>(
    drives.drives.find((d) => d.id === selectedId) ?? drives.drives[0] ?? null
  );

  function busLabel(drive: Drive): string {
    return drive.bus === 'sd' ? m['drives.bus_sd']() : m['drives.bus_usb']();
  }

  function startFormat(request: FormatRequest) {
    if (!selected) return;
    formatting = false;
    lastRequest = request;
    void drives.format(selected, request);
  }

  function retry() {
    const drive = drives.job?.drive;
    if (!drive || !lastRequest) return;
    void drives.format(drive, lastRequest);
  }

  function carName(id: string | null): string {
    if (id === null) return m['drives.backup_unassigned']();
    return garage.cars.find((car) => car.id === id)?.name ?? m['drives.backup_unknown_car']();
  }

  interface BackupRow extends Record<string, string | number> {
    key: string;
    car: string;
    taken: string;
    size: string;
    files: number;
  }

  const backupRows = $derived<BackupRow[]>(
    drives.backups.map((backup) => ({
      key: backup.path,
      car: carName(backup.car_id),
      taken: formatDateTime(backup.taken, i18n.current),
      size: formatBytes(backup.size, i18n.current),
      files: backup.files
    }))
  );
</script>

<Page title={m['nav.drives']()} subtitle={m['drives.subtitle']()}>
  {#if drives.job}
    <div class="job">
      <JobPanel
        job={drives.job}
        onretry={retry}
        ondismiss={() => {
          drives.dismissJob();
        }}
      />
    </div>
  {/if}

  {#if drives.error}
    <Alert tone="danger" title={errorMessage(drives.error.code, drives.error.params)} />
  {:else if drives.loaded && drives.drives.length === 0}
    <EmptyState icon={Icon} title={m['drives.empty_title']()} body={m['drives.empty_body']()} />
  {:else if drives.loaded}
    <div class="layout">
      <ul class="list" aria-label={m['drives.list_label']()}>
        {#each drives.drives as drive (drive.id)}
          <li>
            <button
              type="button"
              class="drive"
              aria-pressed={selected?.id === drive.id}
              onclick={() => (selectedId = drive.id)}
            >
              <span class="name">{drive.model}</span>
              <span class="meta">
                <span>{formatBytes(drive.size, i18n.current)}</span>
                {#if drive.label}
                  <span>{drive.label}</span>
                {/if}
              </span>
              <Badge>{busLabel(drive)}</Badge>
            </button>
          </li>
        {/each}
      </ul>

      {#if selected}
        <section class="detail" aria-labelledby="drive-title">
          <h2 id="drive-title">{selected.model}</h2>
          <dl>
            {#if selected.vendor}
              <dt>{m['drives.vendor']()}</dt>
              <dd>{selected.vendor}</dd>
            {/if}
            <dt>{m['drives.size']()}</dt>
            <dd>{formatBytes(selected.size, i18n.current)}</dd>
            <dt>{m['drives.bus']()}</dt>
            <dd>{busLabel(selected)}</dd>
            <dt>{m['drives.label']()}</dt>
            <dd>{selected.label ?? m['drives.no_label']()}</dd>
            <dt>{m['drives.device']()}</dt>
            <dd><CodeText value={selected.os_path} /></dd>
            {#if selected.mount_points.length > 0}
              <dt>{m['drives.mounted_at']()}</dt>
              <dd>{selected.mount_points.join(', ')}</dd>
            {/if}
          </dl>
          <div class="actions">
            <Button
              variant="danger"
              icon={Eraser}
              disabled={drives.busy}
              onclick={() => (formatting = true)}
            >
              {m['drives.format_action']()}
            </Button>
            <Button
              icon={Gauge}
              disabled={drives.busy}
              onclick={() => {
                checkingCapacity = true;
                formatting = true;
              }}
            >
              {m['drives.check_capacity_action']()}
            </Button>
          </div>
          <p class="muted">{m['drives.format_action_hint']()}</p>
          <p class="muted">{m['drives.check_capacity_hint']()}</p>
        </section>
      {/if}
    </div>
  {/if}

  <section class="backups" aria-labelledby="backups-title">
    <h2 id="backups-title">{m['drives.backups_title']()}</h2>
    {#if drives.backupsError}
      <Alert
        tone="danger"
        title={errorMessage(drives.backupsError.code, drives.backupsError.params)}
      />
    {:else if backupRows.length === 0}
      <p class="muted">{m['drives.backups_empty']()}</p>
    {:else}
      <Table
        caption={m['drives.backups_title']()}
        columns={[
          { key: 'car', label: m['drives.backup_car']() },
          { key: 'taken', label: m['drives.backup_taken']() },
          { key: 'size', label: m['drives.size'](), numeric: true },
          { key: 'files', label: m['drives.backup_files'](), numeric: true }
        ]}
        rows={backupRows}
        rowKey={(row: BackupRow) => row.key}
      />
    {/if}
  </section>
</Page>

<FormatDialog
  open={formatting}
  drive={selected}
  checkCapacity={checkingCapacity}
  onclose={() => {
    formatting = false;
    checkingCapacity = false;
  }}
  onconfirm={(request: FormatRequest) => {
    checkingCapacity = false;
    startFormat(request);
  }}
/>

<style>
  .job {
    margin-bottom: var(--space-6);
  }

  .layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 2fr);
    gap: var(--space-6);
    align-items: start;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .drive {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
    width: 100%;
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
    color: var(--color-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: border-color var(--duration-fast) var(--ease-out);
  }

  .drive:hover {
    border-color: var(--color-border-hover);
  }

  .drive[aria-pressed='true'] {
    border-color: var(--color-accent-border);
    background: var(--color-accent-subtle);
  }

  .drive:focus-visible {
    outline: var(--focus-ring-width) solid var(--color-focus);
    outline-offset: var(--focus-ring-offset);
  }

  .name {
    font-weight: var(--weight-semibold);
  }

  .meta {
    display: flex;
    gap: var(--space-3);
  }

  .meta,
  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .detail,
  .backups {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .detail {
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
  }

  .backups {
    margin-top: var(--space-8);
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

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-2) var(--space-4);
    margin: 0;
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    margin: 0;
  }

  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
