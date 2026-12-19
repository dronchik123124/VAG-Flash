<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    tone?: 'neutral' | 'accent' | 'success' | 'warning' | 'danger';
    children: Snippet;
  }

  let { tone = 'neutral', children }: Props = $props();
</script>

<span class={['badge', tone]}>{@render children()}</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    padding: 0 var(--space-2);
    border: thin solid transparent;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    font-weight: var(--weight-medium);
    white-space: nowrap;
  }

  .neutral {
    background: var(--color-element);
    border-color: var(--color-border-subtle);
    color: var(--color-text-muted);
  }

  .accent {
    background: var(--color-accent-subtle);
    border-color: var(--color-accent-border);
    color: var(--color-accent-on-subtle);
  }

  .success {
    background: var(--color-success-subtle);
    border-color: var(--color-success-border);
    color: var(--color-success-on-subtle);
  }

  .warning {
    background: var(--color-warning-subtle);
    border-color: var(--color-warning-border);
    color: var(--color-warning-on-subtle);
  }

  .danger {
    background: var(--color-danger-subtle);
    border-color: var(--color-danger-border);
    color: var(--color-danger-text);
  }
</style>
