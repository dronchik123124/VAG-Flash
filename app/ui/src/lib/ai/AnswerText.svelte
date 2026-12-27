<script lang="ts">
  import { openExternal } from '#lib/external.ts';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { parseAnswer, type Segment } from './answer.ts';

  let { text, links }: { text: string; links: readonly string[] } = $props();

  const blocks = $derived(parseAnswer(text, links));
</script>

{#snippet inline(segments: Segment[])}
  {#each segments as segment, i (i)}
    {#if segment.kind === 'link'}
      <button
        type="button"
        class="link"
        title={segment.url}
        onclick={() => void openExternal(segment.url)}
      >
        {segment.text}<ExternalLink size={14} aria-hidden="true" />
      </button>
    {:else if segment.kind === 'strong'}
      <strong>{segment.text}</strong>
    {:else if segment.kind === 'code'}
      <code>{segment.text}</code>
    {:else}{segment.text}{/if}
  {/each}
{/snippet}

<div class="answer">
  {#each blocks as block, i (i)}
    {#if block.kind === 'paragraph'}
      <p>{@render inline(block.segments)}</p>
    {:else if block.ordered}
      <ol start={block.start}>
        {#each block.items as item, j (j)}
          <li>{@render inline(item)}</li>
        {/each}
      </ol>
    {:else}
      <ul>
        {#each block.items as item, j (j)}
          <li>{@render inline(item)}</li>
        {/each}
      </ul>
    {/if}
  {/each}
</div>

<style>
  .answer {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    overflow-wrap: anywhere;
  }

  p {
    margin: 0;
    white-space: pre-line;
  }

  ol,
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding-left: var(--space-5);
  }

  strong {
    font-weight: var(--weight-semibold);
  }

  code {
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background: var(--color-element);
    font-size: var(--font-size-sm);
  }

  .link {
    display: inline;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-accent-text);
    font: inherit;
    text-align: start;
    text-decoration: underline;
    cursor: pointer;
  }

  .link :global(svg) {
    display: inline;
    margin-left: var(--space-0-5);
    vertical-align: middle;
  }
</style>
