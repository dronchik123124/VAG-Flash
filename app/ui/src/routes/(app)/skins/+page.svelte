<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { focus } from '#lib/ai/focus.svelte.ts';
  import { catalog } from '#lib/catalog.svelte.ts';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Page from '#lib/components/Page.svelte';
  import Select from '#lib/components/Select.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { commands, inTauri, type SkinView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import SkinCard from '#lib/skins/SkinCard.svelte';
  import BookOpen from '@lucide/svelte/icons/book-open';
  import { onMount } from 'svelte';

  const ALL = '';
  let chosen = $state<string | null>(null);
  let skins = $state<View[] | null>(null);

  onMount(() => {
    void garage.load();
  });

  const car = $derived(
    garage.cars.find((c) => c.id === (chosen ?? prepare.carId)) ??
      (chosen === null ? garage.cars[0] : undefined)
  );
  const mine = $derived(car ? (skins ?? []).filter((s) => s.fit !== 'other_unit') : []);
  const others = $derived(
    car ? (skins ?? []).filter((s) => s.fit === 'other_unit') : (skins ?? [])
  );

  $effect(() => {
    const train = car?.train ?? null;
    if (!inTauri || !catalog.info || !garage.loaded) return;
    let active = true;
    void commands.catalogSkins(train).then((found) => {
      if (active) skins = found;
    });
    return () => {
      active = false;
    };
  });
</script>

<Page title={m['nav.skins']()} subtitle={m['skins.subtitle']()}>
  <Alert tone="info" title={m['skins.intro_title']()}>
    {m['skins.intro_body']()}
    {#snippet action()}
      <Button
        size="sm"
        icon={BookOpen}
        onclick={() => {
          focus.wantedGuide = 'skins/own-skin';
          void goto(resolve('/(app)/guides'));
        }}
      >
        {m['skins.own']()}
      </Button>
    {/snippet}
  </Alert>

  {#if garage.cars.length}
    <Select
      label={m['skins.car']()}
      value={car?.id ?? ALL}
      options={[
        ...garage.cars.map((c) => ({ value: c.id, label: c.name })),
        { value: ALL, label: m['skins.all_units']() }
      ]}
      onchange={(id: string) => {
        chosen = id;
      }}
    />
  {/if}

  {#if car && skins}
    <section aria-labelledby="skins-mine">
      <h2 id="skins-mine">{m['skins.mine']({ car: car.name })}</h2>
      {#if mine.length}
        <div class="grid">
          {#each mine as view (view.skin.id)}<SkinCard {view} car />{/each}
        </div>
      {:else}
        <p class="muted">{m['skins.none']()}</p>
      {/if}
    </section>
  {/if}
  {#if others.length}
    <section aria-labelledby="skins-others">
      <h2 id="skins-others">{car ? m['skins.others']() : m['skins.all_units']()}</h2>
      {#if car}<p class="muted">{m['skins.others_hint']()}</p>{/if}
      <div class="grid">
        {#each others as view (view.skin.id)}<SkinCard {view} car={false} />{/each}
      </div>
    </section>
  {/if}
</Page>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  h2 {
    font-size: var(--font-size-lg);
    line-height: var(--line-height-lg);
    font-weight: var(--weight-semibold);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(calc(var(--space-16) * 5), 1fr));
    gap: var(--space-4);
  }

  .muted {
    color: var(--color-text-muted);
  }
</style>
