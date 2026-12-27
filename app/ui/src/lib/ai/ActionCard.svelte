<script lang="ts">
  import Button from '#lib/components/Button.svelte';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { brandLabel } from '#lib/garage/labels.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import type { AgentAction_Deserialize as AgentAction, Brand } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { goalLabel } from '#lib/prepare/labels.ts';
  import { localized, totalSize } from '#lib/prepare/wizard.ts';
  import Check from '@lucide/svelte/icons/check';
  import X from '@lucide/svelte/icons/x';
  import { fieldLabel } from './labels.ts';

  interface Props {
    action: AgentAction;
    answer: 'open' | 'yes' | 'no';
    onanswer: (approved: boolean) => void;
  }

  let { action, answer, onanswer }: Props = $props();

  function value(field: string, raw: string): string {
    if (field === 'brand') return brandLabel(raw as Brand);
    if (field === 'navigation') return raw === 'true' ? m['garage.yes']() : m['garage.no']();
    return raw;
  }

  const title = $derived.by(() => {
    switch (action.kind) {
      case 'add_car':
        return m['agent.confirm_add_car']();
      case 'update_car':
        return m['agent.confirm_update_car']({ name: action.name });
      case 'start_job':
        return m['agent.confirm_start_job']({ car: action.car });
      case 'start_download':
        return m['agent.confirm_start_download']({ car: action.car });
    }
  });

  const rows = $derived.by((): { label: string; text: string }[] => {
    switch (action.kind) {
      case 'add_car': {
        const { car } = action;
        const fields: [string, string | null | undefined][] = [
          ['name', car.name],
          ['brand', car.brand],
          ['model', car.model],
          ['year', car.year?.toString()],
          ['train', car.train],
          ['mu_version', car.mu_version],
          ['hardware_part_number', car.hardware_part_number],
          ['hardware_version', car.hardware_version],
          ['navigation', car.navigation == null ? null : String(car.navigation)],
          ['map_version', car.component_versions?.['maps']]
        ];
        return fields
          .filter((f): f is [string, string] => typeof f[1] === 'string' && f[1] !== '')
          .map(([field, text]) => ({ label: fieldLabel(field), text: value(field, text) }));
      }
      case 'update_car':
        return action.changes.map((change) => ({
          label: fieldLabel(change.field),
          text:
            change.before == null
              ? value(change.field, change.after)
              : `${value(change.field, change.before)} → ${value(change.field, change.after)}`
        }));
      case 'start_job':
      case 'start_download': {
        const { recipe } = action;
        const total = totalSize(recipe.packages.flatMap((p) => p.files.map((f) => f.size)));
        const size = recipe.firmware_size ?? formatBytes(total.bytes, i18n.current);
        return [
          { label: m['agent.row_goals'](), text: action.goals.map(goalLabel).join(', ') },
          {
            label: m['agent.row_packages'](),
            text: recipe.packages
              .map((p) => (p.name ? localized(p.name, i18n.current) : p.id))
              .join('; ')
          },
          {
            label: m['agent.row_download'](),
            text: total.complete || recipe.firmware_size ? size : m['prepare.size_unknown']()
          },
          { label: m['agent.row_drives'](), text: String(recipe.drives.length) }
        ];
      }
    }
  });

  const yes = $derived.by(() => {
    switch (action.kind) {
      case 'add_car':
        return m['agent.yes_add_car']();
      case 'update_car':
        return m['agent.yes_update_car']();
      case 'start_job':
        return m['agent.yes_start_job']();
      case 'start_download':
        return m['agent.yes_start_download']();
    }
  });
</script>

<section class="action" aria-label={title}>
  <h3>{title}</h3>
  <dl>
    {#each rows as row (row.label)}
      <div>
        <dt>{row.label}</dt>
        <dd>{row.text}</dd>
      </div>
    {/each}
  </dl>
  {#if answer === 'open'}
    <div class="buttons">
      <Button
        variant="primary"
        size="sm"
        icon={Check}
        onclick={() => {
          onanswer(true);
        }}
      >
        {yes}
      </Button>
      <Button
        size="sm"
        icon={X}
        onclick={() => {
          onanswer(false);
        }}
      >
        {m['agent.no']()}
      </Button>
    </div>
  {:else}
    <p class="answered">
      {answer === 'yes' ? m['agent.approved']() : m['agent.declined']()}
    </p>
  {/if}
</section>

<style>
  .action {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    border: thin solid var(--color-accent-border);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  h3 {
    font-size: var(--font-size-base);
    line-height: var(--line-height-base);
    font-weight: var(--weight-semibold);
  }

  dl {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  dl > div {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
    gap: var(--space-3);
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .answered {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
