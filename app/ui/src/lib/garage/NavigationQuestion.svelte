<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { IpcError } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { garage, type Car } from './garage.svelte.ts';

  let { car }: { car: Car } = $props();

  let saving = $state(false);
  let error = $state<IpcError | null>(null);

  /** One missing fact is asked in place instead of sending the owner to the whole form. */
  async function answer(navigation: boolean) {
    saving = true;
    error = null;
    try {
      await garage.update(car.id, {
        name: car.name,
        brand: car.brand,
        model: car.model,
        year: car.year,
        train: car.train,
        mu_version: car.mu_version,
        hardware_part_number: car.hardware_part_number,
        hardware_version: car.hardware_version,
        navigation,
        nav_button: car.nav_button,
        component_versions: car.component_versions,
        notes: car.notes
      });
    } catch (e) {
      error = e instanceof IpcError ? e : new IpcError({ code: 'unknown', params: {} });
    } finally {
      saving = false;
    }
  }
</script>

<div class="question">
  <p class="muted">{m['garage.ask_navigation_hint']()}</p>
  <div class="answers">
    <Button size="sm" disabled={saving} onclick={() => void answer(true)}>
      {m['garage.yes']()}
    </Button>
    <Button size="sm" disabled={saving} onclick={() => void answer(false)}>
      {m['garage.no']()}
    </Button>
  </div>
  {#if error}
    <Alert tone="danger" title={errorMessage(error.code, error.params)} />
  {/if}
</div>

<style>
  .question {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .answers {
    display: flex;
    gap: var(--space-2);
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
