<script lang="ts">
  import Badge from '#lib/components/Badge.svelte';
  import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { stateText } from './availability.ts';

  let { view }: { view: View } = $props();

  const answer = $derived(view.firmware);
  const card = $derived(view.cards.find((c) => c.goal === 'firmware'));
  const tones = {
    installed: 'success',
    documented: 'success',
    reported: 'warning',
    workshop: 'neutral'
  } as const;
  const release = (r: { train: string; mu: string | null }) =>
    [r.train, r.mu].filter(Boolean).join(' · ');
</script>

<div class="firmware">
  {#if answer}
    <p class="line">
      <strong class="mono">{release(answer.release)}</strong>
      <Badge tone={tones[answer.confidence]}>
        {m[`firmware_status.${answer.confidence}`]()}
      </Badge>
    </p>
    <p class="muted">{m[`firmware_status.${answer.confidence}_hint`]()}</p>
  {:else}
    <p>{card ? stateText(card.state, view) : m['firmware_status.none']()}</p>
  {/if}
  {#if view.newest_listed}
    <p class="muted">
      {m['firmware_status.listed']({ train: release(view.newest_listed) })}
    </p>
  {/if}
</div>

<style>
  .firmware {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .mono {
    font-family: var(--font-mono);
    font-weight: var(--weight-medium);
  }

  .muted {
    color: var(--color-text-muted);
  }
</style>
