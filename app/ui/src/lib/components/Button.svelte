<script lang="ts">
  import LoaderCircle from '@lucide/svelte/icons/loader-circle';
  import type { Component, Snippet } from 'svelte';
  import type { HTMLButtonAttributes } from 'svelte/elements';

  interface Props extends HTMLButtonAttributes {
    variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
    size?: 'sm' | 'md';
    icon?: Component<{ size?: number; strokeWidth?: number; 'aria-hidden'?: 'true' }>;
    loading?: boolean;
    /** For labels of unknown length: they break into lines instead of leaving the page. */
    wrap?: boolean;
    children: Snippet;
  }

  let {
    variant = 'secondary',
    size = 'md',
    icon: Icon,
    loading = false,
    wrap = false,
    disabled,
    type = 'button',
    children,
    ...rest
  }: Props = $props();
</script>

<button
  {...rest}
  {type}
  class={['button', variant, size, { loading, wrap }]}
  disabled={disabled || loading}
  aria-busy={loading || undefined}
>
  <span class="content">
    {#if Icon}
      <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
    {/if}
    {@render children()}
  </span>
  {#if loading}
    <!-- The label stays in the layout so the button keeps its width while loading. -->
    <span class="spinner"><LoaderCircle size={16} strokeWidth={1.75} aria-hidden="true" /></span>
  {/if}
</button>

<style>
  .button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: thin solid transparent;
    border-radius: var(--radius-md);
    font-weight: var(--weight-medium);
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color var(--duration-fast) var(--ease-out),
      border-color var(--duration-fast) var(--ease-out),
      color var(--duration-fast) var(--ease-out);
  }

  .content {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }

  .md {
    height: calc(var(--space-8) + var(--space-1));
    padding: 0 var(--space-4);
    font-size: var(--font-size-base);
    line-height: var(--line-height-base);
  }

  .sm {
    height: calc(var(--space-6) + var(--space-1));
    padding: 0 var(--space-3);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .wrap {
    max-width: 100%;
    height: auto;
    padding-block: var(--space-1);
    white-space: normal;
    overflow-wrap: anywhere;
    text-align: start;
  }

  .wrap .content :global(svg) {
    flex-shrink: 0;
  }

  .primary {
    background: var(--color-accent-solid);
    color: var(--color-on-accent);
  }

  .primary:hover:not(:disabled) {
    background: var(--color-accent-solid-hover);
  }

  .secondary {
    background: var(--color-bg);
    border-color: var(--color-border);
    color: var(--color-text);
  }

  .secondary:hover:not(:disabled) {
    background: var(--color-element-hover);
    border-color: var(--color-border-hover);
  }

  .ghost {
    background: transparent;
    color: var(--color-text);
  }

  .ghost:hover:not(:disabled) {
    background: var(--color-element-hover);
  }

  .danger {
    background: var(--color-danger-solid);
    color: var(--color-on-danger);
  }

  .danger:hover:not(:disabled) {
    background: var(--color-danger-solid-hover);
  }

  .button:disabled {
    cursor: not-allowed;
  }

  .button:disabled:not(.loading) {
    background: var(--color-element);
    border-color: transparent;
    color: var(--color-text-muted);
  }

  .loading {
    cursor: progress;
  }

  .loading .content {
    visibility: hidden;
  }

  .spinner {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .spinner :global(svg) {
    animation: spin calc(var(--duration-normal) * 4) linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(1turn);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner :global(svg) {
      animation: none;
    }
  }
</style>
