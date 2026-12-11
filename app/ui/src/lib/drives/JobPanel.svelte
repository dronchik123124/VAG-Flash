<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import Select from '#lib/components/Select.svelte';
  import Stepper from '#lib/components/Stepper.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { formatBytes } from './bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import HardDriveDownload from '@lucide/svelte/icons/hard-drive-download';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import { drives, type JobState } from './drives.svelte.ts';
  import { stageLabel } from './labels.ts';

  interface Props {
    job: JobState;
    /** Runs the refused format again once the backup is saved. */
    onretry: () => void;
    ondismiss: () => void;
  }

  let { job, onretry, ondismiss }: Props = $props();

  const UNASSIGNED = '';
  let carId = $state<string>(UNASSIGNED);
  const backupSaved = $derived(job.kind === 'backup' && !job.running && job.error === null);

  const steps = $derived.by(() => {
    const current = job.stages.indexOf(job.stage);
    const finished = !job.running && job.result !== null;
    return job.stages.map((stage, i) => ({
      label: stageLabel(stage),
      state:
        finished || i < current
          ? ('done' as const)
          : i === current
            ? ('current' as const)
            : ('upcoming' as const)
    }));
  });

  const needsBackup = $derived(job.kind === 'format' && job.error?.code === 'backup_not_saved');

  const carOptions = $derived([
    { value: UNASSIGNED, label: m['drives.backup_unassigned']() },
    ...garage.cars.map((car) => ({ value: car.id, label: car.name }))
  ]);

  const result = $derived(job.result);
  const clean = $derived(
    result !== null &&
      result.missing.length === 0 &&
      result.mismatched.length === 0 &&
      result.unexpected.length === 0
  );

  async function saveBackup() {
    const drive = job.drive;
    await drives.saveBackup(drive, carId === UNASSIGNED ? null : carId);
  }
</script>

<section aria-labelledby="job-title">
  <h2 id="job-title">
    {job.kind === 'format'
      ? m['drives.job_format_title']({ model: job.drive.model })
      : m['drives.job_backup_title']({ model: job.drive.model })}
  </h2>

  <Stepper label={m['drives.stages']()} {steps} />

  {#if job.running}
    <ProgressBar
      label={stageLabel(job.stage)}
      value={job.total > 0 ? job.done : undefined}
      max={job.total > 0 ? job.total : undefined}
    />
    <p class="muted">{m['drives.job_running_hint']()}</p>
  {:else if job.error && needsBackup}
    <Alert tone="warning" title={m['drives.backup_found_title']()}>
      <p>{m['drives.backup_found_body']()}</p>
      {#if job.error.params.found}
        <CodeText value={job.error.params.found} />
      {/if}
    </Alert>
    <Select label={m['drives.backup_car']()} options={carOptions} bind:value={carId} />
    <div class="actions">
      <Button variant="primary" icon={HardDriveDownload} onclick={() => void saveBackup()}>
        {m['drives.backup_save']()}
      </Button>
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
    </div>
  {:else if backupSaved}
    <Alert tone="success" title={m['drives.backup_saved']()} />
    <div class="actions">
      <Button variant="primary" icon={RotateCcw} onclick={onretry}>
        {m['drives.format_again']()}
      </Button>
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
    </div>
  {:else if job.error}
    <Alert tone="danger" title={errorMessage(job.error.code, job.error.params)} />
    <div class="actions">
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
    </div>
  {:else if result}
    {#if result.capacity_checked}
      <Alert
        tone="success"
        title={m['drives.capacity_ok']({
          size: formatBytes(result.capacity_bytes, i18n.current)
        })}
      />
    {/if}
    {#if clean}
      <Alert tone="success" title={m['drives.verify_clean']()} />
    {:else}
      <Alert tone="danger" title={m['drives.verify_failed']()}>
        <ul>
          {#each result.missing as path (path)}
            <li>{m['drives.verify_missing']({ path })}</li>
          {/each}
          {#each result.mismatched as item (item.path)}
            <li>{m['drives.verify_mismatched']({ path: item.path })}</li>
          {/each}
          {#each result.unexpected as item (item.path)}
            <li>
              {item.os_junk
                ? m['drives.verify_os_junk']({ path: item.path })
                : m['drives.verify_unexpected']({ path: item.path })}
            </li>
          {/each}
        </ul>
      </Alert>
    {/if}
    {#if job.stages.includes('eject')}
      <p class="muted">{result.ejected ? m['drives.ejected']() : m['drives.not_ejected']()}</p>
    {/if}
    <div class="actions">
      <Button variant="ghost" onclick={ondismiss}>{m['common.close']()}</Button>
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

  ul {
    margin: 0;
    padding-left: var(--space-5);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
