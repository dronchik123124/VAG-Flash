<script lang="ts">
  import Badge from '#lib/components/Badge.svelte';
  import { formatDate, formatMonth } from '#lib/drives/bytes.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { localized } from '#lib/prepare/wizard.ts';

  interface Props {
    view: View;
    /** The region chosen in the wizard; the first one otherwise. */
    mapId?: string | null;
    /** The package name; the garage card leaves it out. */
    name?: boolean;
  }

  let { view, mapId, name = false }: Props = $props();

  const pkg = $derived(view.maps.find((p) => p.id === mapId) ?? view.maps[0]);
  const release = $derived(pkg?.release);
  const installed = $derived(view.maps_installed);
</script>

{#if pkg}
  <div class="maps">
    {#if name && pkg.name}<p>{localized(pkg.name, i18n.current)}</p>{/if}
    {#if release}
      <p class="line">
        <strong>
          {m['map_status.release']({ month: formatMonth(release.published, i18n.current) })}
        </strong>
        {#if release.newest}<Badge tone="success">{m['map_status.newest']()}</Badge>
        {:else}<Badge tone="warning">{m['map_status.not_newest']()}</Badge>{/if}
      </p>
    {/if}
    <p class="muted">
      {[
        m['map_status.version']({ version: pkg.version }),
        release?.label ? m['map_status.label']({ label: release.label }) : null,
        release?.data
          ? m['map_status.data']({ month: formatMonth(release.data, i18n.current) })
          : null
      ]
        .filter(Boolean)
        .join(' · ')}
    </p>
    {#if release?.newest && pkg.checked}
      <p class="muted">
        {m['map_status.checked']({ date: formatDate(pkg.checked, i18n.current) })}
      </p>
    {/if}
    {#if installed}
      <p class="line">
        <span>
          {m['map_status.installed']({ version: installed.version ?? installed.entered })}
          {#if installed.published && installed.exact}
            · {formatMonth(installed.published, i18n.current)}
          {:else if installed.published}
            · {m['map_status.after']({ month: formatMonth(installed.published, i18n.current) })}
          {/if}
        </span>
        {#if installed.newest}<Badge tone="success">{m['map_status.newest']()}</Badge>
        {:else if installed.published}<Badge tone="warning">
            {m['map_status.outdated']()}
          </Badge>{/if}
      </p>
    {:else}
      <p class="muted">{m['map_status.unknown']()}</p>
    {/if}
  </div>
{/if}

<style>
  .maps {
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

  .muted {
    color: var(--color-text-muted);
  }
</style>
