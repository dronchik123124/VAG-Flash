<script lang="ts">
  import { openExternal } from '#lib/external.ts';
  import { m } from '#lib/paraglide/messages.js';
  import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
  import type { Car } from './garage.svelte.ts';
  import Button from '#lib/components/Button.svelte';
  import ScrollArea from '#lib/components/ScrollArea.svelte';
  import ExternalLink from '@lucide/svelte/icons/external-link';

  let { view, car }: { view: View; car: Car | null } = $props();
  type Release = View['candidates'][number];
  const latest = $derived(view.candidates.filter((r) => r.latest && !r.conflict));
  const target = $derived(view.route.at(-1));
  const current = $derived(view.cards.find((c) => c.goal === 'firmware')?.state === 'current');
</script>

{#snippet release(r: Release)}
  <span>{[r.train, r.mu, r.size].filter(Boolean).join(' · ')}</span>
{/snippet}

{#snippet installed()}
  {#if car}{[car.train, car.mu_version].filter(Boolean).join(' · ')}{:else}{m[
      'garage.unknown'
    ]()}{/if}
{/snippet}

<div class="firmware">
  <p><strong>{m['availability.installed']()}</strong> · {@render installed()}</p>
  <p>
    <strong>{m['availability.recommended']()}</strong> ·
    {#if target}{@render release(target)}{:else if current}{@render installed()}{:else}{m[
        'availability.no_path'
      ]()}{/if}
  </p>
  <p>
    <strong>{m['availability.latest']()}</strong> ·
    {#if latest.length === 1 && latest[0]}{@render release(latest[0])}
      {#if latest[0].train.toUpperCase() !== target?.train.toUpperCase() && latest[0].train.toUpperCase() !== car?.train.toUpperCase()}{m[
          'availability.unconfirmed'
        ]()}{/if}
    {:else}{m['availability.unknown_order']()}{/if}
  </p>
  {#each view.candidates.filter((r) => r.transition === 'service') as item (item.train)}
    <p><strong>{m['availability.service']()}</strong> · {@render release(item)}</p>
  {/each}
  {#if view.route.length}
    <strong>{m['availability.route']()}</strong>
    <ol>
      {#each view.route as item, i (item.train)}
        <li>
          {#if i === 0}{m['availability.next']()} ·
          {/if}{@render release(item)}
        </li>
      {/each}
    </ol>
  {/if}
  {#if view.candidates.length}
    <details>
      <summary>{m['availability.candidates']()} ({view.candidates.length})</summary>
      <ScrollArea label={m['availability.candidates']()}>
        {#each view.candidates as item, i (i)}
          <div class="entry">
            <strong>{@render release(item)}</strong>
            {#if item.variants?.length}
              <p>{m['manifest.variants']()} · {item.variants.join(', ')}</p>
            {/if}
            {#if item.conflict}<p>{m['availability.conflict']()}</p>{/if}
            {#if item.transition}<p>{m[`availability.${item.transition}`]()}</p>{/if}
            {#if item.checked}<p>{m['availability.checked']({ date: item.checked })}</p>{/if}
            {#each item.sources as url, j (j)}
              {#if url.startsWith('https://')}
                <Button
                  wrap
                  variant="ghost"
                  size="sm"
                  icon={ExternalLink}
                  onclick={() => void openExternal(url)}
                >
                  <span>
                    {m['garage.where_source']({ number: j + 1 })} · {url.split('/')[2]}
                    {#if item.evidence[j]?.url === url}
                      · {m[`availability.evidence_${item.evidence[j].kind}`]()}{/if}
                  </span>
                </Button>
              {:else}<p>{url}</p>{/if}
            {/each}
          </div>
        {/each}
      </ScrollArea>
    </details>
  {/if}
</div>

<style>
  .firmware {
    display: grid;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
    grid-template-columns: minmax(0, 1fr);
  }
  .entry {
    padding-block: var(--space-2);
  }
  .entry + .entry {
    border-top: thin solid var(--color-border-subtle);
  }
  .entry strong {
    font-weight: var(--weight-medium);
  }
  p,
  ol {
    margin: 0;
  }
  summary {
    cursor: pointer;
  }
</style>
