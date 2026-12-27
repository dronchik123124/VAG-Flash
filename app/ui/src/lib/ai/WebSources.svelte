<script lang="ts">
  import Button from '#lib/components/Button.svelte';
  import { openExternal } from '#lib/external.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';

  let { sources }: { sources: readonly { url: string; title: string }[] } = $props();

  const host = (url: string) => URL.parse(url)?.hostname.replace(/^www\./, '') ?? url;
</script>

<section aria-label={m['agent.sources']()}>
  <h3>{m['agent.sources']()}</h3>
  <ul>
    {#each sources as { url, title } (url)}
      <li>
        <!-- The app opens only https pages; the rest are named. -->
        {#if url.startsWith('https://')}
          <Button
            wrap
            size="sm"
            variant="ghost"
            icon={ExternalLink}
            title={url}
            onclick={() => void openExternal(url)}
          >
            <span>{title} · {host(url)}</span>
          </Button>
        {:else}
          {title} · {url}
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  section {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    overflow-wrap: anywhere;
  }

  h3 {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    font-weight: var(--weight-medium);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
</style>
