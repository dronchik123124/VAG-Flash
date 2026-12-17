<script lang="ts">
  import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { localized } from '#lib/prepare/wizard.ts';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import type { Car } from './garage.svelte.ts';
  import { type Card, stateText } from './availability.ts';
  let {
    card,
    view,
    car,
    mapId
  }: { card: Card; view: View; car: Car | null; mapId?: string | null } = $props();
  const installed = $derived(car?.component_versions[card.goal]);
  const packages = $derived(
    card.goal === 'maps' && view.maps.length
      ? view.maps.filter((p) => !mapId || p.id === mapId)
      : card.package
        ? [card.package]
        : []
  );
</script>

<div>
  <strong>{stateText(card.state, view)}</strong>
  {#if installed}<p>{m['availability.installed']()} · {installed}</p>{/if}
  {#each packages as pkg (pkg.id)}
    <p>
      {pkg.name ? localized(pkg.name, i18n.current) : m['availability.catalog']()} · {pkg.version}
      {#if pkg.files.length && pkg.files.every((f) => f.size)}
        · {formatBytes(
          pkg.files.reduce((sum, f) => sum + (f.size ?? 0), 0),
          i18n.current
        )}{/if}
      {#if installed === pkg.version}
        · {m['availability.matches']()}{/if}
    </p>
  {/each}
</div>

<style>
  div {
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
    color: var(--color-text-muted);
  }
</style>
