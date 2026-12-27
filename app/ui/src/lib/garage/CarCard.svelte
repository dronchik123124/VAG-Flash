<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import TrainDetails from './TrainDetails.svelte';
  import ManifestCheck from './ManifestCheck.svelte';
  import FirmwareDetails from './FirmwareDetails.svelte';
  import PackageInfo from './PackageInfo.svelte';
  import { goalLabel } from '#lib/prepare/labels.ts';
  import FirmwareStatus from './FirmwareStatus.svelte';
  import MapStatus from './MapStatus.svelte';
  import CarSkins from '#lib/skins/CarSkins.svelte';
  import NavigationQuestion from './NavigationQuestion.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { mibHelperUrl, mibVaultUrl, openExternal } from '#lib/external.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import {
    commands,
    inTauri,
    type GoalsView_Serialize as View,
    type DecodedTrain_Serialize as Unit
  } from '#lib/ipc/index.ts';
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

  let unit = $state<Unit | null>(null);
  const familyId = $derived(unit?.family);
  let view = $state<View | null>(null);
  let retry = $state(0);
  let failed = $state(false);
  const firmware = $derived(view?.cards.find((c) => c.goal === 'firmware'));

  $effect(() => {
    const generation = retry;
    view = null;
    unit = null;
    failed = false;
    if (!inTauri || !catalog.info) return;
    let current = true;
    void Promise.all([commands.decodeTrain(car.train), commands.prepareGoals(car.id)])
      .then(([decoded, result]) => {
        if (!current || generation !== retry) return;
        unit = decoded.status === 'ok' ? decoded.data : null;
        if (result.status === 'ok') view = result.data;
        else failed = true;
      })
      .catch(() => {
        if (current) failed = true;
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

  <p class="muted">{m['garage.mu_version']()} · {car.mu_version ?? m['garage.unknown']()}</p>
  {#if view && firmware}
    <dl class="status">
      <div>
        <dt>{m['firmware_status.title']()}</dt>
        <dd><FirmwareStatus {view} /></dd>
      </div>
      {#if view.maps.length}
        <div>
          <dt>{m['map_status.title']()}</dt>
          <dd><MapStatus {view} /></dd>
        </div>
      {:else if view.cards.some((c) => c.state === 'need_navigation')}
        <div>
          <dt>{m['garage.ask_navigation']()}</dt>
          <dd><NavigationQuestion {car} /></dd>
        </div>
      {/if}
    </dl>
  {:else if view?.blocked}
    <p>{errorMessage(view.blocked.code, view.blocked.params)}</p>
  {:else if failed || !catalog.info}
    <p>{m['availability.failed']()}</p>
    <Button
      size="sm"
      onclick={() => {
        retry++;
        if (!catalog.info) void catalog.sync();
      }}
    >
      {m['availability.retry']()}
    </Button>
  {:else if !view}
    <p>{m['availability.checking']()}</p>
  {/if}
  <details class="details">
    <summary>{m['availability.details']()}</summary>
    <div class="info">
      {#if unit}<TrainDetails train={unit} observedMu={car.mu_version} />{/if}
      <p>
        {m['garage.hardware_part_number']()} · {car.hardware_part_number ?? m['garage.unknown']()}
      </p>
      <p>{m['garage.hardware_version']()} · {car.hardware_version ?? m['garage.unknown']()}</p>
      <p>
        {m['garage.navigation']()} · {car.navigation === null
          ? m['garage.unknown']()
          : car.navigation
            ? m['garage.yes']()
            : m['garage.no']()}
      </p>
      {#if unit?.prefix === 'MST2' && ['delphi', 'technisat_preh'].includes(unit.supplier)}
        {#key car}
          <ManifestCheck carId={car.id} />
        {/key}
      {/if}
      {#if view}
        {#if view.notice}<p class="muted">{view.notice[i18n.current]}</p>{/if}
        {#if firmware}<FirmwareDetails {view} {car} />{/if}
        {#each view.cards.filter((c) => c.goal !== 'firmware') as card (card.goal)}
          <section class="notes">
            <h3>{goalLabel(card.goal)}</h3>
            <PackageInfo {view} {card} {car} />
          </section>
        {/each}
      {/if}
    </div>
  </details>

  <CarSkins train={car.train} />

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
    <div class="links">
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
  </div>
</article>

<style>
  article {
    overflow-wrap: anywhere;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  header {
    flex-wrap: wrap;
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
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin: 0;
  }

  dt {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
  }

  dd {
    margin: 0;
  }

  summary {
    cursor: pointer;
  }
  /* The way to close a long card stays in view. */
  .details[open] > summary {
    position: sticky;
    top: calc(-1 * var(--page-padding));
    z-index: 1;
    padding-block: var(--space-2);
    background: var(--color-bg);
  }
  .info {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-top: var(--space-3);
    font-size: var(--font-size-sm);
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

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .spacer {
    flex: 1;
  }
</style>
