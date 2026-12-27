<script lang="ts">
  import Check from '@lucide/svelte/icons/check';
  import { m } from '#lib/paraglide/messages.js';

  interface Step {
    label: string;
    state: 'done' | 'current' | 'upcoming';
  }

  interface Props {
    steps: Step[];
    label: string;
  }

  let { steps, label }: Props = $props();
</script>

<ol class="stepper" aria-label={label}>
  {#each steps as step, index (index)}
    <li class={step.state} aria-current={step.state === 'current' ? 'step' : undefined}>
      <span class="marker">
        {#if step.state === 'done'}
          <Check size={12} strokeWidth={3} aria-hidden="true" />
          <span class="visually-hidden">{m['common.step_done']()}</span>
        {:else}
          <span class="tabular-nums">{index + 1}</span>
        {/if}
      </span>
      <span class="label">{step.label}</span>
    </li>
  {/each}
</ol>

<style>
  .stepper {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    position: relative;
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    color: var(--color-text-muted);
  }

  li:not(:last-child)::after {
    content: '';
    flex: 1;
    min-width: var(--space-4);
    border-top: thin solid var(--color-border-subtle);
  }

  .marker {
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
  }

  /* Six names do not fit in a narrow window; the current one still does. */
  @media (width < 1100px) {
    li:not(.current) .label {
      position: absolute;
      clip-path: inset(50%);
    }
  }

  .label {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .done .marker {
    background: var(--color-accent-subtle);
    border-color: var(--color-accent-border);
    color: var(--color-accent-on-subtle);
  }

  .current {
    color: var(--color-text);
  }

  .current .marker {
    background: var(--color-accent-solid);
    border-color: var(--color-accent-solid);
    color: var(--color-on-accent);
  }
</style>
