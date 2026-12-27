<script lang="ts">
  import { catalog } from '#lib/catalog.svelte.ts';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import { openExternal } from '#lib/external.ts';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { i18n } from '#lib/i18n.svelte.ts';
  import type { DecodedTrain_Serialize as DecodedTrain } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { familyName, regionMeaning, supplierLabel } from './labels.ts';

  let { train, observedMu }: { train: DecodedTrain; observedMu: string | null } = $props();
  const record = $derived(train.catalog_build);

  function withMeaning(region: string): string {
    const meaning = regionMeaning(region);
    return meaning === undefined ? region : `${region} (${meaning})`;
  }

  const rows = $derived(
    [
      {
        label: m['garage.decoded_family'](),
        value: familyName(catalog.family(train.family), train.family, i18n.current),
        mono: false
      },
      { label: m['garage.decoded_supplier'](), value: supplierLabel(train.supplier), mono: false },
      train.region === null
        ? null
        : {
            label: m['garage.decoded_region'](),
            value: withMeaning(train.region),
            mono: false
          },
      train.brand === null
        ? null
        : { label: m['garage.decoded_brand'](), value: train.brand, mono: true },
      train.platform === null
        ? null
        : { label: m['garage.decoded_platform'](), value: train.platform, mono: true },
      train.build === null
        ? null
        : { label: m['garage.decoded_build'](), value: train.build, mono: true },
      record
        ? { label: m['garage.catalog_mu'](), value: record.mu ?? m['garage.unknown'](), mono: true }
        : null,
      record?.variants?.length
        ? { label: m['manifest.variants'](), value: record.variants.join(', '), mono: true }
        : null,
      train.raw_parts.length === 0
        ? null
        : { label: m['garage.decoded_raw'](), value: train.raw_parts.join('_'), mono: true }
    ].filter((row) => row !== null)
  );
</script>

<dl aria-label={m['garage.decoded_label']()}>
  {#each rows as row (row.label)}
    <div>
      <dt>{row.label}</dt>
      <dd class:mono={row.mono}>{row.value}</dd>
    </div>
  {/each}
</dl>

{#if record?.archive_preview}
  <Alert tone="info" title={m['garage.archive_preview']({ train: train.canonical })}>
    {m['garage.archive_hint']()}
  </Alert>
{/if}
{#if record}
  {#if record.conflict || (!record.archive_preview && observedMu && record.mu && record.mu !== observedMu)}
    <Alert tone="warning" title={m['garage.status_conflict']()} />
  {/if}
  <details>
    <summary>{m['garage.build_sources']()} ({record.sources.length})</summary>
    {#each record.sources as { url, kind }, i (i)}
      {#if url.startsWith('https://')}
        <Button
          wrap
          variant="ghost"
          size="sm"
          icon={ExternalLink}
          onclick={() => void openExternal(url)}
        >
          <span>
            {m['garage.where_source']({ number: i + 1 })} · {url.split('/')[2]} ·
            {m[`availability.evidence_${kind}`]()}
          </span>
        </Button>
      {:else}
        {url}
      {/if}
    {/each}
  </details>
{:else if catalog.info && train.build}
  <p>{m['garage.status_no_data']()}</p>
{/if}

<style>
  details {
    margin-top: var(--space-2);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }

  summary {
    cursor: pointer;
  }

  dl {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(calc(var(--space-16) * 3), 1fr));
    gap: var(--space-3) var(--space-6);
    margin: 0;
  }

  dt {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
  }

  dd {
    margin: 0;
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  .mono {
    font-family: var(--font-mono);
  }
</style>
