<script lang="ts">
  import type { Snippet } from 'svelte';

  let { label, children }: { label: string; children: Snippet } = $props();
</script>

<!-- Focusable so the keyboard can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div role="region" aria-label={label} tabindex="0">
  {@render children()}
</div>

<style>
  div {
    max-height: calc(var(--space-16) * 5);
    margin-top: var(--space-2);
    padding-inline: var(--space-3);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  @media print {
    div {
      max-height: none;
    }
  }
</style>
