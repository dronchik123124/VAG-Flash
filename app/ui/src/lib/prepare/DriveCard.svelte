<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import Checkbox from '#lib/components/Checkbox.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import Select from '#lib/components/Select.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { ARM_TIMEOUT_MS, ArmedConfirm } from '#lib/drives/confirm.ts';
  import { drives, sameDrive, type Drive } from '#lib/drives/drives.svelte.ts';
  import { stageLabel } from '#lib/drives/labels.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import type { IpcError, PlannedDriveView_Serialize as PlannedDrive } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Check from '@lucide/svelte/icons/check';
  import Eraser from '@lucide/svelte/icons/eraser';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import HardDriveDownload from '@lucide/svelte/icons/hard-drive-download';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import ScanSearch from '@lucide/svelte/icons/scan-search';
  import { onDestroy } from 'svelte';
  import { filesystemLabel, roleLabel } from './labels.ts';
  import { prepare } from './prepare.svelte.ts';

  interface Props {
    planned: PlannedDrive;
    /** Clock for the two-step confirmation; tests pass their own. */
    now?: () => number;
  }

  let { planned, now = () => Date.now() }: Props = $props();

  const NONE = '';
  /** The drive as it was when the user picked it, to notice a swapped card. */
  let picked = $state<Drive | null>(null);
  /** The user asked to write an already finished card again. */
  let again = $state(false);
  let capacityCheck = $state(false);
  /** Never saved: after a restart or a new card the user confirms again. */
  let cardBackup = $state(false);
  let armed = $state(false);
  let backupSaved = $state(false);
  let backupError = $state<IpcError | null>(null);
  const confirm = new ArmedConfirm(() => now());
  let disarmTimer: ReturnType<typeof setTimeout> | undefined;

  const record = $derived(prepare.job?.drives.find((d) => d.index === planned.index) ?? null);
  const work = $derived(prepare.drives[planned.index] ?? null);
  const drive = $derived(
    drives.drives.find((d) => picked !== null && sameDrive(d, picked)) ?? null
  );
  const driveId = $derived(picked?.id ?? NONE);
  const tooSmall = $derived(drive !== null && drive.size < planned.required_size);
  let selecting = $state(false);
  const busy = $derived(selecting || !!work?.running);
  const customRadio = $derived(
    prepare.job?.files.find((f) => f.package === 'audi_rsdb' && f.name === 'VW_STL_DB.sqlite')
  );

  async function chooseRadio(reset: boolean) {
    disarm();
    selecting = true;
    try {
      await prepare.chooseRadio(planned.index, reset ? null : m['radio.choose_custom']());
    } finally {
      selecting = false;
    }
  }
  const needsIdentity = $derived(planned.mode === 'clean' && !work?.identity);
  const needsBackup = $derived(planned.mode === 'clean' && !cardBackup);
  const size = (bytes: number) => formatBytes(bytes, i18n.current);

  const driveOptions = $derived([
    { value: NONE, label: m['prepare.drive_choose']() },
    ...drives.drives.map((d) => ({
      value: d.id,
      label: `${d.model} · ${size(d.size)}${d.label ? ` · ${d.label}` : ''}`
    }))
  ]);

  function disarm() {
    confirm.reset();
    armed = false;
    clearTimeout(disarmTimer);
  }

  $effect(() => {
    const watched = [driveId, capacityCheck, cardBackup, work?.identity?.label];
    if (watched.length > 0) disarm();
  });

  function pick(id: string) {
    picked = drives.drives.find((d) => d.id === id) ?? null;
    // A different drive needs its own identity check and its own backup.
    cardBackup = false;
    backupSaved = false;
    prepare.forgetDrive(planned.index);
  }

  // The card was taken out or swapped. What was confirmed for it, the name
  // read from it and the promise that its files are copied, was about the
  // other card. The last result stays on screen.
  $effect(() => {
    if (picked === null || drive !== null || busy) return;
    picked = null;
    cardBackup = false;
    prepare.forgetIdentity(planned.index);
  });

  onDestroy(() => {
    clearTimeout(disarmTimer);
  });

  function activate() {
    if (!drive || tooSmall || needsBackup) return;
    if (confirm.activate()) {
      disarm();
      backupSaved = false;
      again = false;
      void prepare.write(planned.index, drive, capacityCheck, cardBackup);
      return;
    }
    armed = confirm.armed;
    clearTimeout(disarmTimer);
    disarmTimer = setTimeout(() => {
      armed = false;
    }, ARM_TIMEOUT_MS);
  }

  async function saveBackup() {
    if (!drive) return;
    backupSaved = await drives.saveBackup(drive, prepare.carId);
    backupError = backupSaved ? null : (drives.job?.error ?? null);
    drives.dismissJob();
  }
</script>

<section class="card" aria-labelledby="drive-{planned.index}">
  <div class="head">
    <h3 id="drive-{planned.index}">
      {m['prepare.drive_title']({
        index: String(planned.index + 1),
        roles: planned.roles.map(roleLabel).join(', ')
      })}
    </h3>
    <Badge>{filesystemLabel(planned.filesystem)}</Badge>
    {#if record}
      <Badge tone="success">
        {record.manual ? m['prepare.drive_done_manual']() : m['prepare.drive_done']()}
      </Badge>
    {/if}
  </div>

  {#if planned.packages.includes('audi_rsdb') && !record}
    <p class="muted">
      {customRadio
        ? m['radio.custom']({ hash: customRadio.sha256.slice(0, 12) })
        : m['radio.original']()}
    </p>
    <div class="actions">
      <Button size="sm" disabled={busy} onclick={() => void chooseRadio(false)}>
        {m['radio.choose_custom']()}
      </Button>
      {#if customRadio}
        <Button size="sm" variant="ghost" disabled={busy} onclick={() => void chooseRadio(true)}>
          {m['radio.restore']()}
        </Button>
      {/if}
    </div>
  {/if}

  <p class="muted">
    {planned.sizes_complete
      ? m['prepare.drive_needs']({ size: size(planned.required_size) })
      : planned.required_size > 0
        ? m['prepare.size_at_least']({ size: size(planned.required_size) })
        : m['prepare.drive_needs_unknown']()}
    {#if planned.max_size != null}
      · {m['prepare.drive_max']({ size: size(planned.max_size) })}
    {/if}
    {#if planned.label}
      · <span class="mono">{planned.label}</span>
    {/if}
  </p>

  {#if record && !again && !busy}
    <Alert tone="success" title={m['prepare.drive_ready']()}>
      <p>
        {work?.result && !work.result.ejected && !record.manual
          ? m['prepare.drive_ready_eject']()
          : m['prepare.drive_ready_take']()}
      </p>
      {#if work?.result?.capacity_checked}
        <p>
          {m['drives.capacity_ok']({
            size: formatBytes(work.result.capacity_bytes, i18n.current)
          })}
        </p>
      {/if}
    </Alert>
    {#if !record.manual && prepare.job?.outcome === null}
      <div class="actions">
        <Button size="sm" variant="ghost" icon={RotateCcw} onclick={() => (again = true)}>
          {m['prepare.drive_again']()}
        </Button>
      </div>
    {/if}
  {:else if !planned.writable}
    <Alert tone="info" title={m['prepare.manual_title']()}>
      <p>
        {m['prepare.manual_body']({ filesystem: filesystemLabel(planned.filesystem) })}
      </p>
    </Alert>
    {#if work?.running}
      <ProgressBar
        label={m['prepare.staging']()}
        value={work.total > 0 ? work.done : undefined}
        max={work.total > 0 ? work.total : undefined}
      />
    {/if}
    {#if work?.manualPath}
      <span class="label">{m['prepare.manual_folder']()}</span>
      <CodeText value={work.manualPath} />
    {/if}
    {#if work?.error}
      <Alert tone="danger" title={errorMessage(work.error.code, work.error.params)} />
    {/if}
    <div class="actions">
      <Button
        icon={FolderOpen}
        loading={busy}
        onclick={() => void prepare.stageManual(planned.index)}
      >
        {m['prepare.manual_build']()}
      </Button>
      <Button
        variant="primary"
        icon={Check}
        disabled={!work?.manualPath}
        onclick={() => void prepare.confirmManual(planned.index)}
      >
        {m['prepare.manual_confirm']()}
      </Button>
    </div>
  {:else}
    {#if planned.mode === 'format'}
      <Alert tone="warning" title={m['prepare.format_warning']()} />
    {:else}
      <Alert tone="info" title={m['prepare.clean_info']()} />
    {/if}

    {#if drives.drives.length === 0}
      <p class="muted">{m['prepare.drive_insert']()}</p>
    {:else}
      <Select
        label={m['prepare.drive_select']()}
        options={driveOptions}
        value={driveId}
        disabled={busy}
        onchange={pick}
      />
    {/if}

    {#if tooSmall}
      <Alert tone="danger" title={m['error.prepare_drive_too_small']()} />
    {:else if drive}
      {#if planned.mode === 'format' && planned.filesystem === 'fat32'}
        <Checkbox
          label={m['drives.capacity_check']()}
          disabled={busy}
          bind:checked={capacityCheck}
        />
      {:else if planned.filesystem === 'exfat'}
        <p class="muted">{m['prepare.exfat_note']()}</p>
      {/if}
      {#if work?.identity}
        <Alert tone="info" title={m['prepare.identity_found']()}>
          <p>
            {m['prepare.identity_body']({
              label: work.identity.label,
              size: size(work.identity.size)
            })}
          </p>
        </Alert>
      {/if}
      {#if planned.mode === 'clean'}
        <Checkbox
          label={m['prepare.card_backup_confirm']()}
          disabled={busy}
          bind:checked={cardBackup}
        />
      {/if}
    {/if}

    {#if work && busy}
      {@const busyLabel =
        work.phase === 'staging'
          ? m['prepare.staging']()
          : work.phase === 'identity'
            ? m['prepare.identity_reading']()
            : stageLabel(work.stage)}
      <p role="status">{busyLabel}</p>
      <ProgressBar
        label={busyLabel}
        value={work.total > 0 ? work.done : undefined}
        max={work.total > 0 ? work.total : undefined}
      />
      <p class="muted">{m['drives.job_running_hint']()}</p>
    {/if}

    {#if work?.result?.capacity_checked}
      <Alert
        tone="success"
        title={m['drives.capacity_ok']({
          size: formatBytes(work.result.capacity_bytes, i18n.current)
        })}
      />
    {/if}

    {#if work?.result && !work.verified}
      <Alert tone="danger" title={m['drives.verify_failed']()}>
        <ul>
          {#each work.result.missing as path (path)}
            <li>{m['drives.verify_missing']({ path })}</li>
          {/each}
          {#each work.result.mismatched as item (item.path)}
            <li>{m['drives.verify_mismatched']({ path: item.path })}</li>
          {/each}
          {#each work.result.unexpected as item (item.path)}
            <li>{m['drives.verify_unexpected']({ path: item.path })}</li>
          {/each}
        </ul>
      </Alert>
    {/if}

    {#if work?.error?.code === 'backup_not_saved' && !backupSaved}
      <Alert tone="warning" title={m['drives.backup_found_title']()}>
        <p>{m['drives.backup_found_body']()}</p>
      </Alert>
      <div class="actions">
        <Button variant="primary" icon={HardDriveDownload} onclick={() => void saveBackup()}>
          {m['drives.backup_save']()}
        </Button>
      </div>
      {#if backupError}
        <Alert tone="danger" title={errorMessage(backupError.code, backupError.params)} />
      {/if}
    {:else if backupSaved}
      <Alert tone="success" title={m['prepare.backup_saved_retry']()} />
    {:else if work?.error}
      <Alert tone="danger" title={errorMessage(work.error.code, work.error.params)} />
    {/if}

    {#if armed}
      <Alert tone="danger" title={m['drives.confirm_again']()} />
    {/if}

    <div class="actions">
      {#if planned.mode === 'clean'}
        <Button
          icon={ScanSearch}
          disabled={!drive || busy}
          onclick={() => drive && void prepare.readIdentity(planned.index, drive)}
        >
          {m['prepare.identity_read']()}
        </Button>
      {/if}
      <Button
        variant="danger"
        icon={Eraser}
        disabled={!drive || tooSmall || busy || needsIdentity || needsBackup}
        onclick={activate}
      >
        {armed
          ? m['drives.erase_confirm']()
          : planned.mode === 'format'
            ? m['prepare.write_format']()
            : m['prepare.write_clean']()}
      </Button>
    </div>
  {/if}
</section>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  .head,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  h3,
  p {
    margin: 0;
  }

  h3 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  ul {
    margin: 0;
    padding-left: var(--space-5);
  }

  .muted,
  .label {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .mono {
    font-family: var(--font-mono);
  }
</style>
