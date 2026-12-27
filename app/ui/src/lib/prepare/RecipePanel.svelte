<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import { formatBytes, formatMonth } from '#lib/drives/bytes.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import type { RecipeView_Serialize as RecipeView } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { filesystemLabel, kindLabel, roleLabel } from './labels.ts';
  import { localized, totalSize } from './wizard.ts';

  let { recipe }: { recipe: RecipeView } = $props();

  const size = (bytes: number) => formatBytes(bytes, i18n.current);

  function releaseText(release: { published: string; newest?: boolean }): string {
    const when = m['map_status.release']({ month: formatMonth(release.published, i18n.current) });
    return release.newest ? `${when} · ${m['map_status.newest']()}` : when;
  }

  function tone(severity: 'info' | 'warning' | 'danger'): 'info' | 'warning' | 'danger' {
    return severity;
  }
</script>

<div class="recipe">
  {#if recipe.firmware_path.length > 0}
    <p>{m['prepare.firmware_path']({ path: recipe.firmware_path.join(' → ') })}</p>
  {/if}
  {#if recipe.target_build}
    <p>
      {m['prepare.recipe_target_build']({ build: recipe.firmware_target ?? recipe.target_build })}
    </p>
  {/if}
  {#each recipe.up_to_date as kind (kind)}
    <Alert tone="success" title={m['prepare.recipe_up_to_date']({ kind: kindLabel(kind) })} />
  {/each}

  {#if recipe.packages.length > 0}
    <section aria-labelledby="recipe-packages">
      <h3 id="recipe-packages">{m['prepare.recipe_packages']()}</h3>
      <ul class="list">
        {#each recipe.packages as pkg (pkg.id)}
          {@const total = totalSize(pkg.files.map((f) => f.size))}
          <li>
            <div class="head">
              <span class="name">{pkg.name ? localized(pkg.name, i18n.current) : pkg.id}</span>
              <Badge>{kindLabel(pkg.kind)}</Badge>
              {#if pkg.reason !== 'goal'}
                <Badge tone="accent">{m['prepare.recipe_required']()}</Badge>
              {/if}
              {#if pkg.expert_only}
                <Badge tone="warning">{m['prepare.recipe_expert_only']()}</Badge>
              {/if}
            </div>
            <div class="meta">
              <span>
                {m['prepare.recipe_version']({
                  version:
                    pkg.version === 'import'
                      ? (recipe.target_build ?? m['guides.target']())
                      : pkg.version === 'local'
                        ? m['radio.local']()
                        : pkg.version
                })}
              </span>
              {#if pkg.release}
                <span>{releaseText(pkg.release)}</span>
              {/if}
              <span>
                {pkg.kind === 'firmware' && recipe.firmware_size
                  ? m['prepare.mirror_size']({ size: recipe.firmware_size })
                  : total.complete
                    ? size(total.bytes)
                    : total.bytes > 0
                      ? m['prepare.size_at_least']({ size: size(total.bytes) })
                      : m['prepare.size_unknown']()}
              </span>
              {#if pkg.files.every((f) => f.checksum)}
                <span>{m['prepare.recipe_checksum']()}</span>
              {:else}
                <span>{m['prepare.recipe_no_checksum']()}</span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if recipe.drives.length > 0}
    <section aria-labelledby="recipe-drives">
      <h3 id="recipe-drives">
        {m['prepare.recipe_drives']({ count: String(recipe.drives.length) })}
      </h3>
      <ul class="list">
        {#each recipe.drives as drive (drive.index)}
          <li>
            <div class="head">
              <span class="name">{drive.roles.map(roleLabel).join(', ')}</span>
              <Badge>{filesystemLabel(drive.filesystem)}</Badge>
              <Badge tone={drive.mode === 'format' ? 'danger' : 'neutral'}>
                {drive.mode === 'format' ? m['prepare.mode_format']() : m['prepare.mode_clean']()}
              </Badge>
              {#if !drive.writable}
                <Badge tone="warning">{m['prepare.drive_manual']()}</Badge>
              {/if}
            </div>
            <div class="meta">
              <span>
                {drive.sizes_complete
                  ? m['prepare.drive_needs']({ size: size(drive.required_size) })
                  : drive.required_size > 0
                    ? m['prepare.size_at_least']({ size: size(drive.required_size) })
                    : m['prepare.drive_needs_unknown']()}
              </span>
              {#if drive.max_size != null}
                <span>{m['prepare.drive_max']({ size: size(drive.max_size) })}</span>
              {/if}
              {#if drive.label}
                <span class="mono">{drive.label}</span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
      {#if recipe.drives.some( (d, i) => recipe.drives.some((o, j) => j < i && o.roles.some( (r) => d.roles.includes(r) )) )}
        <p class="muted">{m['prepare.drives_own_root']()}</p>
      {/if}
    </section>
  {/if}

  {#if recipe.warnings.length > 0}
    <section aria-labelledby="recipe-warnings">
      <h3 id="recipe-warnings">{m['prepare.recipe_warnings']()}</h3>
      {#each recipe.warnings as warning (warning.id)}
        <Alert
          tone={tone(warning.severity)}
          title={warning.symptom ? localized(warning.symptom, i18n.current) : warning.id}
        >
          {#if warning.cause}
            <p>{localized(warning.cause, i18n.current)}</p>
          {/if}
          {#if warning.fix}
            <p>{localized(warning.fix, i18n.current)}</p>
          {/if}
        </Alert>
      {/each}
    </section>
  {/if}
</div>

<style>
  .recipe,
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .recipe {
    gap: var(--space-5);
  }

  h3,
  p {
    margin: 0;
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  h3 {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-semibold);
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
  }

  .head,
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .name {
    font-weight: var(--weight-medium);
  }

  .meta {
    gap: var(--space-4);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .mono {
    font-family: var(--font-mono);
  }
</style>
