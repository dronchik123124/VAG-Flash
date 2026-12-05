<script lang="ts">
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import IconButton from '#lib/components/IconButton.svelte';
  import { m } from '#lib/paraglide/messages.js';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import type { LibraryRow } from './library.ts';

  interface Props {
    rows: LibraryRow[];
    /** The package being checked, if any; only one check runs at a time. */
    checkingId?: string | null;
    busy?: boolean;
    onverify: (id: string) => void;
    onreveal: (id: string) => void;
    ondelete: (id: string) => void;
  }

  let { rows, checkingId = null, busy = false, onverify, onreveal, ondelete }: Props = $props();

  let deleting = $state<LibraryRow | null>(null);

  function confirmDelete() {
    if (!deleting) return;
    const id = deleting.id;
    deleting = null;
    ondelete(id);
  }
</script>

<div class="wrapper">
  <table>
    <caption class="visually-hidden">{m['library.table_caption']()}</caption>
    <thead>
      <tr>
        <th scope="col">{m['library.col_name']()}</th>
        <th scope="col">{m['library.col_kind']()}</th>
        <th scope="col">{m['library.col_version']()}</th>
        <th scope="col" class="numeric">{m['library.col_size']()}</th>
        <th scope="col">{m['library.col_state']()}</th>
        <th scope="col">{m['library.col_last_used']()}</th>
        <th scope="col"><span class="visually-hidden">{m['library.col_actions']()}</span></th>
      </tr>
    </thead>
    <tbody>
      {#each rows as row (row.id)}
        <tr>
          <th scope="row" class="row-header">
            <span class="name">
              <span class="title">{row.name}</span>
              {#if row.retired}
                <span class="muted">{m['library.not_in_catalog']()}</span>
              {:else}
                <span class="mono muted">{row.id}</span>
              {/if}
              {#if row.missing.length > 0}
                <span class="warning">
                  {m['library.missing_files']({ files: row.missing.join(', ') })}
                </span>
              {/if}
            </span>
          </th>
          <td>{row.kind}</td>
          <td class="mono">{row.version}</td>
          <td class="numeric">{row.size}</td>
          <td>
            <span class="state">
              <Badge tone={row.stateTone}>{row.stateLabel}</Badge>
              {#if row.checkedAt}
                <span class="muted">{m['library.checked_at']({ date: row.checkedAt })}</span>
              {/if}
            </span>
          </td>
          <td>{row.lastUsed}</td>
          <td>
            <span class="actions">
              <IconButton
                icon={ShieldCheck}
                label={m['library.action_verify']()}
                size="sm"
                disabled={checkingId !== null || busy}
                onclick={() => {
                  onverify(row.id);
                }}
              />
              <IconButton
                icon={FolderOpen}
                label={m['library.action_reveal']()}
                size="sm"
                onclick={() => {
                  onreveal(row.id);
                }}
              />
              <IconButton
                icon={Trash2}
                label={m['library.action_delete']()}
                size="sm"
                disabled={checkingId === row.id || busy}
                onclick={() => (deleting = row)}
              />
            </span>
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<Dialog
  open={deleting !== null}
  title={m['library.delete_title']({ name: deleting?.name ?? '' })}
  description={m['library.delete_description']({ size: deleting?.size ?? '' })}
  onclose={() => (deleting = null)}
>
  {#snippet actions()}
    <Button variant="ghost" onclick={() => (deleting = null)}>{m['common.cancel']()}</Button>
    <Button variant="danger" icon={Trash2} onclick={confirmDelete}>
      {m['library.delete_confirm']()}
    </Button>
  {/snippet}
</Dialog>

<style>
  .wrapper {
    overflow-x: auto;
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
  }

  table {
    width: 100%;
    border-collapse: collapse;
  }

  th,
  td {
    padding: var(--space-2) var(--space-3);
    text-align: left;
    vertical-align: top;
    border-bottom: thin solid var(--color-border-subtle);
  }

  tbody tr:last-child > * {
    border-bottom: none;
  }

  thead th {
    background: var(--color-bg-subtle);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    font-weight: var(--weight-medium);
    white-space: nowrap;
  }

  .row-header {
    font-weight: var(--weight-regular);
  }

  .name {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
  }

  .title {
    font-weight: var(--weight-medium);
  }

  .numeric {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .muted,
  .warning {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .muted {
    color: var(--color-text-muted);
  }

  .warning {
    color: var(--color-warning-text);
  }

  .state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-1);
  }
</style>
