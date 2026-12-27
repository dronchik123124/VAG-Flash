<script lang="ts">
  import type { PhotoValues } from '#lib/ai/image.ts';
  import Button from '#lib/components/Button.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import PhotoReader from '#lib/ai/PhotoReader.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { prepare } from './prepare.svelte.ts';
  let { name }: { name: string } = $props();
  let train = $state('');
  let mu = $state('');
  let photo = $state(false);
  async function confirm() {
    await prepare.install(train, mu);
    await garage.load();
  }
</script>

<div class="fields">
  <p>{m['journey.observe']({ name })}</p>
  <PhotoReader
    onresult={(values: PhotoValues) => {
      // A photo of one screen rarely shows both; keep what is typed.
      train = values.train ?? train;
      mu = values.muVersion ?? mu;
      photo = true;
    }}
  />
  {#if photo}<p>{m['photo.filled_body']()}</p>{/if}
  <TextField label={m['garage.train']()} bind:value={train} autocomplete="off" />
  <TextField label={m['garage.mu_version']()} bind:value={mu} autocomplete="off" />
  <Button
    variant="primary"
    disabled={!train.trim() || !mu.trim() || prepare.installing}
    onclick={() => void confirm()}
  >
    {m['journey.confirm']({ name })}
  </Button>
</div>

<style>
  .fields {
    display: grid;
    gap: var(--space-3);
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>
