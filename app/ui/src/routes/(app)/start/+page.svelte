<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { assistant } from '#lib/ai/assistant.svelte.ts';
  import { focus } from '#lib/ai/focus.svelte.ts';
  import Button from '#lib/components/Button.svelte';
  import Page from '#lib/components/Page.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import CreditCard from '@lucide/svelte/icons/credit-card';
  import Map from '@lucide/svelte/icons/map';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import { start } from '#lib/start/start.svelte.ts';
  import { onMount } from 'svelte';

  onMount(() => {
    void garage.load();
  });

  const hasCar = $derived(garage.cars.length > 0);

  function guide(id: string) {
    focus.wantedGuide = id;
    void goto(resolve('/(app)/guides'));
  }

  async function skip() {
    // The section is gone from the menu either way; if this cannot be saved,
    // it is back at the next launch.
    await start.set(true).catch(() => undefined);
    void goto(resolve('/(app)/garage'));
  }

  const steps = $derived([
    {
      title: m['start.step1'](),
      body: m['start.step1_body'](),
      action: m['start.step1_action'](),
      primary: false,
      run: () => {
        guide('find-train/generic');
      }
    },
    {
      title: m['start.step2'](),
      body: m['start.step2_body'](),
      action: m['start.step2_action'](),
      primary: !hasCar,
      run: () => void goto(resolve('/(app)/garage/new'))
    },
    {
      title: m['start.step3'](),
      body: m['start.step3_body'](),
      // Without a car the next page has nothing to offer.
      action: hasCar ? m['start.step3_action']() : null,
      primary: hasCar,
      run: () => void goto(resolve('/(app)/prepare'))
    },
    {
      title: m['start.step4'](),
      body: m['start.step4_body'](),
      action: m['start.step4_action'](),
      primary: false,
      run: () => {
        guide('card/choose');
      }
    },
    { title: m['start.step5'](), body: m['start.step5_body'](), action: null }
  ]);

  const notes = [
    { icon: ShieldCheck, text: m['start.safety_card']() },
    { icon: Map, text: m['start.safety_maps']() },
    { icon: TriangleAlert, text: m['start.safety_firmware']() },
    { icon: CreditCard, text: m['start.safety_card_original']() }
  ];
</script>

<Page title={m['nav.start']()} subtitle={m['start.subtitle']()}>
  {#if !start.hidden}
    <div class="skip">
      <p>{m['start.skip_hint']()}</p>
      <Button size="sm" onclick={() => void skip()}>{m['start.skip']()}</Button>
    </div>
  {/if}

  <section aria-labelledby="how">
    <h2 id="how">{m['start.steps_title']()}</h2>
    <ol>
      {#each steps as step, i (i)}
        <li>
          <span class="number" aria-hidden="true">{i + 1}</span>
          <div class="body">
            <h3>{step.title}</h3>
            <p>{step.body}</p>
            {#if step.action}
              <div>
                <Button variant={step.primary ? 'primary' : 'secondary'} onclick={step.run}>
                  {step.action}
                </Button>
              </div>
            {/if}
          </div>
        </li>
      {/each}
    </ol>
  </section>

  <section aria-labelledby="know">
    <h2 id="know">{m['start.safety_title']()}</h2>
    <ul>
      {#each notes as note (note.text)}
        {@const Icon = note.icon}
        <li>
          <Icon size={20} strokeWidth={1.75} aria-hidden="true" />
          <p>{note.text}</p>
        </li>
      {/each}
    </ul>
  </section>

  <section aria-labelledby="ask">
    <h2 id="ask">{m['start.ask_title']()}</h2>
    <p>{m['start.ask_body']()}</p>
    <div class="actions">
      <Button onclick={() => void goto(resolve('/(app)/guides'))}>{m['start.guides']()}</Button>
      <Button
        onclick={() => {
          assistant.ask();
        }}
      >
        {m['start.ask']()}
      </Button>
    </div>
  </section>
</Page>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  h3 {
    margin: 0;
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-semibold);
  }

  p {
    margin: 0;
    color: var(--color-text-muted);
  }

  ol,
  ul {
    display: grid;
    gap: var(--space-4);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: start;
    gap: var(--space-3);
  }

  li > :global(svg) {
    flex-shrink: 0;
    color: var(--color-text-muted);
  }

  .number {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: var(--space-6);
    height: var(--space-6);
    border: thin solid var(--color-border);
    border-radius: 50%;
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    font-weight: var(--weight-medium);
    font-variant-numeric: tabular-nums;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .skip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
