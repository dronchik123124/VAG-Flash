<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import EmptyState from '#lib/components/EmptyState.svelte';
  import Page from '#lib/components/Page.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import CarCard from '#lib/garage/CarCard.svelte';
  import { garage, type Car } from '#lib/garage/garage.svelte.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { IpcError } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Icon from '@lucide/svelte/icons/car';
  import Plus from '@lucide/svelte/icons/plus';
  import { onMount } from 'svelte';

  let deleting = $state<Car | null>(null);
  let busy = $state(false);
  let deleteError = $state<string | null>(null);
  let startingOver = $state(false);
  let aside = $state<string | null>(null);
  const damaged = $derived(garage.error?.code === 'garage_read_failed');

  onMount(() => {
    void garage.load();
  });

  function add() {
    void goto(resolve('/(app)/garage/new'));
  }

  function edit(car: Car) {
    void goto(resolve('/(app)/garage/[id]', { id: car.id }));
  }

  function closeDelete() {
    deleting = null;
    deleteError = null;
  }

  async function startOver() {
    startingOver = false;
    try {
      aside = await garage.startOver();
    } catch {
      // The list still shows why it cannot be read.
      await garage.load();
    }
  }

  async function confirmDelete() {
    if (!deleting || busy) return;
    busy = true;
    try {
      await garage.remove(deleting.id);
      closeDelete();
    } catch (error) {
      deleteError =
        error instanceof IpcError ? errorMessage(error.code, error.params) : m['error.unknown']();
    } finally {
      busy = false;
    }
  }
</script>

<Page title={m['nav.garage']()} subtitle={m['garage.subtitle']()}>
  {#if garage.error}
    <Alert tone="danger" title={errorMessage(garage.error.code, garage.error.params)}>
      {#if damaged}
        <p>{m['garage.damaged_body']()}</p>
      {/if}
      {#snippet action()}
        <Button onclick={() => void garage.load()}>{m['garage.try_again']()}</Button>
        {#if damaged}
          <Button onclick={() => (startingOver = true)}>{m['garage.start_over']()}</Button>
        {/if}
      {/snippet}
    </Alert>
  {:else if garage.loaded && garage.cars.length === 0}
    {#if aside}
      <Alert title={m['garage.put_aside']()}><p class="path">{aside}</p></Alert>
    {/if}
    <EmptyState icon={Icon} title={m['garage.empty_title']()} body={m['garage.empty_body']()}>
      {#snippet action()}
        <Button variant="primary" icon={Plus} onclick={add}>{m['garage.add']()}</Button>
      {/snippet}
    </EmptyState>
  {:else if garage.loaded}
    <div class="toolbar">
      <Button variant="primary" icon={Plus} onclick={add}>{m['garage.add']()}</Button>
    </div>
    <ul>
      {#each garage.cars as car (car.id)}
        <li>
          <!-- Remounting on a catalog update recomputes the family and firmware status. -->
          {#key catalog.info?.version}
            <CarCard
              {car}
              onedit={() => {
                edit(car);
              }}
              ondelete={() => {
                deleting = car;
              }}
            />
          {/key}
        </li>
      {/each}
    </ul>
  {/if}
</Page>

<Dialog
  open={startingOver}
  title={m['garage.start_over_title']()}
  description={m['garage.start_over_body']()}
  onclose={() => (startingOver = false)}
>
  {#snippet actions()}
    <Button onclick={() => (startingOver = false)}>{m['common.cancel']()}</Button>
    <Button variant="primary" onclick={() => void startOver()}>{m['garage.start_over']()}</Button>
  {/snippet}
</Dialog>

<Dialog
  open={deleting !== null}
  title={m['garage.delete_title']({ name: deleting?.name ?? '' })}
  description={m['garage.delete_body']()}
  onclose={closeDelete}
>
  {#if deleteError}
    <Alert tone="danger" title={deleteError} />
  {/if}
  {#snippet actions()}
    <Button variant="ghost" onclick={closeDelete}>{m['common.cancel']()}</Button>
    <Button variant="danger" loading={busy} onclick={() => void confirmDelete()}>
      {m['garage.delete_confirm']()}
    </Button>
  {/snippet}
</Dialog>

<style>
  .toolbar {
    display: flex;
    justify-content: flex-end;
    margin-bottom: var(--space-4);
  }

  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(calc(var(--space-16) * 7), 1fr));
    /* An opened card must not stretch the ones next to it. */
    align-items: start;
    gap: var(--space-4);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .path {
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
