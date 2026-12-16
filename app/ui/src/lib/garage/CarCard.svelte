<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { mibHelperUrl, mibVaultUrl, openExternal } from '#lib/external.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { commands, inTauri, type FirmwareView } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import ListChecks from '@lucide/svelte/icons/list-checks';
  import Pencil from '@lucide/svelte/icons/pencil';
  import Trash from '@lucide/svelte/icons/trash-2';
  import type { Car } from './garage.svelte.ts';
  import { brandLabel, familyName } from './labels.ts';

  interface Props {
    car: Car;
    onedit: () => void;
    ondelete: () => void;
  }

  let { car, onedit, ondelete }: Props = $props();

  let familyId = $state<string | null>(null);
  let view = $state<FirmwareView | null>(null);
  const status = $derived(view?.status ?? { kind: 'no_data' as const });

  $effect(() => {
    const train = car.train;
    if (!inTauri || !catalog.info) return;
    let current = true;
    void Promise.all([
      commands.decodeTrain(train),
      commands.trainFirmwareStatus(train, car.mu_version, car.brand)
    ]).then(([decoded, firmware]) => {
      if (!current) return;
      familyId = decoded.status === 'ok' ? decoded.data.family : null;
      view = firmware;
    });
    return () => {
      current = false;
    };
  });

  const subtitle = $derived(
    [car.brand ? brandLabel(car.brand) : null, car.model, car.year?.toString()]
      .filter((part) => part !== null && part !== undefined && part !== '')
      .join(' ')
  );

  const statusText = $derived(
    status.kind === 'up_to_date'
      ? m['garage.status_up_to_date']()
      : status.kind === 'newer_known'
        ? m['garage.status_newer_known']({ build: status.build })
        : status.kind === 'conflict'
          ? m['garage.status_conflict']()
          : status.kind === 'unconfirmed'
            ? m['garage.status_unconfirmed']()
            : m['garage.status_no_data']()
  );
</script>

<article aria-labelledby={`car-${car.id}`}>
  <header>
    <div>
      <h2 id={`car-${car.id}`}>{car.name}</h2>
      {#if subtitle}
        <p class="muted">{subtitle}</p>
      {/if}
    </div>
    {#if familyId}
      <Badge tone="accent">{familyName(catalog.family(familyId), familyId, i18n.current)}</Badge>
    {/if}
  </header>

  <CodeText value={car.train} />

  {#if view?.mu || view?.series}
    <p class="muted">
      {m['garage.catalog_release']({ details: [view.mu, view.series].filter(Boolean).join(' · ') })}
    </p>
  {/if}
  <p class={['status', status.kind]}>{statusText}</p>
  {#if view?.notice}
    <p class="muted">{view.notice[i18n.current]}</p>
  {/if}

  {#if car.notes.trim() !== ''}
    <section class="notes" aria-label={m['garage.notes']()}>
      <h3>{m['garage.notes']()}</h3>
      <p>{car.notes.trim()}</p>
    </section>
  {/if}

  <div class="actions">
    <Button
      variant="primary"
      size="sm"
      icon={ListChecks}
      onclick={() => {
        prepare.forCar(car.id);
        void goto(resolve('/(app)/prepare'));
      }}
    >
      {m['garage.prepare']()}
    </Button>
    <Button size="sm" icon={Pencil} onclick={onedit}>{m['garage.edit']()}</Button>
    <Button size="sm" variant="ghost" icon={Trash} onclick={ondelete}>
      {m['garage.delete']()}
    </Button>
    <span class="spacer"></span>
    <Button
      size="sm"
      variant="ghost"
      icon={ExternalLink}
      onclick={() => void openExternal(mibHelperUrl(car.train))}
    >
      {m['garage.lookup_mib_helper']()}
    </Button>
    <Button
      size="sm"
      variant="ghost"
      icon={ExternalLink}
      onclick={() => void openExternal(mibVaultUrl(car.train))}
    >
      {m['garage.lookup_mib_vault']()}
    </Button>
  </div>
</article>

<style>
  article {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-3);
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

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .status {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  .up_to_date {
    color: var(--color-success-text);
  }

  .conflict,
  .newer_known {
    color: var(--color-warning-text);
  }

  .no_data {
    color: var(--color-text-muted);
  }

  .notes {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-3);
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
  }

  .notes h3 {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    font-weight: var(--weight-medium);
  }

  .notes p {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .spacer {
    flex: 1;
  }
</style>
