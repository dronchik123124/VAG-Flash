<script lang="ts">
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import Card from '#lib/components/Card.svelte';
  import CodeText from '#lib/components/CodeText.svelte';
  import { formatDate, formatPageSize } from '#lib/drives/bytes.ts';
  import { openExternal } from '#lib/external.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import type { SkinView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';

  let { view, car }: { view: View; car: boolean } = $props();

  const skin = $derived(view.skin);
  const text = (t: { en: string; uk: string }) => t[i18n.current];
  const fits = {
    same_release: 'success',
    unknown_release: 'warning',
    other_release: 'warning',
    other_unit: 'neutral'
  } as const;
</script>

<Card title={text(skin.name)}>
  <div class="badges">
    {#if car}<Badge tone={fits[view.fit]}>{m[`skins.fit_${view.fit}`]()}</Badge>{/if}
    <Badge tone={skin.state === 'patched' ? 'danger' : 'neutral'}>
      {m[`skins.state_${skin.state}`]()}
    </Badge>
  </div>
  <p>{text(skin.summary)}</p>
  {#if skin.note}<p class="muted">{text(skin.note)}</p>{/if}
  <p class="muted">
    {[
      skin.builds?.length ? m['skins.made_from']({ builds: skin.builds.join(', ') }) : null,
      skin.size && formatPageSize(skin.size, i18n.current),
      m['skins.checked']({ date: formatDate(skin.checked, i18n.current) })
    ]
      .filter(Boolean)
      .join(' · ')}
  </p>
  {#if skin.state !== 'patched'}
    {#if skin.sha256}
      <details>
        <summary>{m['skins.checksum']()}</summary>
        <CodeText value={skin.sha256} />
      </details>
    {/if}
    <div>
      <Button size="sm" icon={ExternalLink} onclick={() => void openExternal(skin.page)}>
        {m['skins.open']()}
      </Button>
    </div>
  {/if}
</Card>

<style>
  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  p {
    overflow-wrap: anywhere;
  }

  .muted,
  summary {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    color: var(--color-text-muted);
  }
</style>
