<script lang="ts">
  import Button from '#lib/components/Button.svelte';
  import { openExternal } from '#lib/external.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { filesystemLabel } from './labels.ts';
  import type { ReleaseView_Serialize as Release } from '#lib/ipc/index.ts';
  let {
    train,
    mu,
    route,
    confirmed = 0,
    unpacked = null,
    bytes = 0,
    stopped = false
  }: {
    train: string;
    mu: string | null;
    route: Release[];
    confirmed?: number;
    unpacked?: number | null;
    bytes?: number;
    stopped?: boolean;
  } = $props();
</script>

<section class="journey">
  <h3>{m['journey.title']()}</h3>
  <p>{m['journey.start']()} · {train} {mu ?? ''}</p>
  <ol>
    {#each route as release, i (release.train)}
      <li aria-current={i === confirmed && !stopped ? 'step' : undefined}>
        <details open={i === confirmed && !stopped}>
          <summary>
            {release.train}
            {release.mu ?? ''} ·
            {i < confirmed
              ? m['journey.confirmed']()
              : stopped
                ? m['journey.stopped']()
                : i === confirmed
                  ? m['journey.next']()
                  : m['journey.locked']()}
            · {i + 1 === route.length ? m['journey.final']() : m['journey.required']()}
          </summary>
          <p>
            {[
              release.size,
              release.media,
              release.filesystem && filesystemLabel(release.filesystem),
              release.checksum ? m['journey.hash']() : m['journey.no_hash'](),
              release.checked
            ]
              .filter(Boolean)
              .join(' · ')}
          </p>
          {#if i === confirmed && bytes > 0}<p>
              {m['journey.space']({ size: formatBytes(bytes, i18n.current) })}
            </p>{/if}
          {#if i === confirmed && unpacked}<p>
              {m['journey.unpacked']({ size: formatBytes(unpacked, i18n.current) })}
            </p>{/if}
          {#each release.warnings as warning, k (k)}<p>{warning[i18n.current]}</p>{/each}
          {#if release.sources.length}
            <details>
              <summary>{m['availability.evidence']()}</summary>
              {#each release.sources as source, i (i)}
                {#if source.startsWith('https://')}
                  <Button size="sm" variant="ghost" onclick={() => void openExternal(source)}>
                    {m['garage.where_source']({ number: i + 1 })} · {source.split('/')[2]}
                  </Button>
                {:else}<p>{source}</p>{/if}
              {/each}
            </details>
          {/if}
        </details>
      </li>
    {/each}
  </ol>
  {#if confirmed === route.length}
    <p>{m['journey.done']({ count: confirmed })}</p>
  {:else if !stopped}
    <p>{m['journey.rule']({ count: route.length - confirmed })}</p>
  {/if}
</section>

<style>
  .journey {
    overflow-wrap: anywhere;
    padding: var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
  }
  summary {
    cursor: pointer;
  }
  li {
    margin-block: var(--space-2);
  }
  p {
    font-size: var(--font-size-sm);
  }
  li[aria-current] summary {
    font-weight: var(--weight-semibold);
  }
</style>
