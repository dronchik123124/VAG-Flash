<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Checkbox from '#lib/components/Checkbox.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import Select from '#lib/components/Select.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Eraser from '@lucide/svelte/icons/eraser';
  import { onDestroy } from 'svelte';
  import { formatBytes } from './bytes.ts';
  import { ARM_TIMEOUT_MS, ArmedConfirm, validLabel } from './confirm.ts';
  import type { Drive, FormatRequest } from './drives.svelte.ts';

  interface Props {
    open: boolean;
    drive: Drive | null;
    onclose: () => void;
    onconfirm: (request: FormatRequest) => void;
    /** Opens with the capacity check already ticked. */
    checkCapacity?: boolean;
    /** Clock for the two-step confirmation; tests pass their own. */
    now?: () => number;
  }

  let {
    open,
    drive,
    onclose,
    onconfirm,
    checkCapacity = false,
    now = () => Date.now()
  }: Props = $props();

  type Cluster = '32768' | '4096';

  let label = $state('VAGFLASH');
  let cluster = $state<Cluster>('32768');
  let capacityCheck = $state(false);
  let armed = $state(false);

  $effect(() => {
    if (open) capacityCheck = checkCapacity;
  });
  const confirm = new ArmedConfirm(() => now());
  let disarmTimer: ReturnType<typeof setTimeout> | undefined;

  const labelOk = $derived(validLabel(label));

  function disarm() {
    confirm.reset();
    armed = false;
    clearTimeout(disarmTimer);
  }

  // Any change to what will happen asks for confirmation again.
  $effect(() => {
    // Read to subscribe; the values themselves are not needed here.
    const watched = [label, cluster, capacityCheck, drive?.id, open];
    if (watched.length > 0) disarm();
  });

  onDestroy(() => {
    clearTimeout(disarmTimer);
  });

  function activate() {
    if (!drive || !labelOk) return;
    if (confirm.activate()) {
      disarm();
      onconfirm({ label, cluster_size: Number(cluster), capacity_check: capacityCheck });
      return;
    }
    armed = confirm.armed;
    clearTimeout(disarmTimer);
    disarmTimer = setTimeout(() => {
      armed = false;
    }, ARM_TIMEOUT_MS);
  }

  const clusterOptions = $derived([
    { value: '32768' as const, label: m['drives.cluster_32k']() },
    { value: '4096' as const, label: m['drives.cluster_4k']() }
  ]);
</script>

<Dialog
  {open}
  title={m['drives.format_title']()}
  description={drive
    ? m['drives.format_warning']({
        model: drive.model,
        size: formatBytes(drive.size, i18n.current),
        label: drive.label ?? m['drives.no_label']()
      })
    : undefined}
  {onclose}
>
  {#if drive}
    <dl>
      <dt>{m['drives.model']()}</dt>
      <dd>{drive.model}</dd>
      <dt>{m['drives.size']()}</dt>
      <dd>{formatBytes(drive.size, i18n.current)}</dd>
      <dt>{m['drives.label']()}</dt>
      <dd>{drive.label ?? m['drives.no_label']()}</dd>
    </dl>
    <TextField
      label={m['drives.new_label']()}
      bind:value={label}
      mono
      maxlength={11}
      hint={m['drives.new_label_hint']()}
      error={labelOk ? undefined : m['drives.new_label_invalid']()}
    />
    <Select label={m['drives.cluster_size']()} options={clusterOptions} bind:value={cluster} />
    <Checkbox label={m['drives.capacity_check']()} bind:checked={capacityCheck} />
    {#if armed}
      <Alert tone="danger" title={m['drives.confirm_again']()} />
    {/if}
  {/if}
  {#snippet actions()}
    <Button variant="ghost" onclick={onclose}>{m['common.cancel']()}</Button>
    <Button variant="danger" icon={Eraser} disabled={!drive || !labelOk} onclick={activate}>
      {armed ? m['drives.erase_confirm']() : m['drives.erase']()}
    </Button>
  {/snippet}
</Dialog>

<style>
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
