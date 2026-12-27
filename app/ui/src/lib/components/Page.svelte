<script lang="ts">
  import { assistant } from '#lib/ai/assistant.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import MessageSquare from '@lucide/svelte/icons/message-square';
  import Button from './Button.svelte';
  import type { Snippet } from 'svelte';

  interface Props {
    title: string;
    subtitle?: string;
    children: Snippet;
  }

  let { title, subtitle, children }: Props = $props();
</script>

<svelte:head>
  <title>{title} - {m.app_name()}</title>
</svelte:head>

<div class="page">
  <header>
    <div>
      <h1>{title}</h1>
      {#if subtitle}
        <p>{subtitle}</p>
      {/if}
    </div>
    {#if !assistant.panel}
      <div data-print="hide">
        <Button
          size="sm"
          icon={MessageSquare}
          onclick={() => {
            assistant.ask();
          }}
        >
          {m['agent.open']()}
        </Button>
      </div>
    {/if}
  </header>
  {@render children()}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    max-width: var(--content-max-width);
  }

  header {
    display: flex;
    align-items: start;
    justify-content: space-between;
    gap: var(--space-4);
  }

  header > div:first-child {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  h1 {
    font-size: var(--font-size-xl);
    line-height: var(--line-height-xl);
    font-weight: var(--weight-semibold);
  }

  p {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    color: var(--color-text-muted);
  }
</style>
