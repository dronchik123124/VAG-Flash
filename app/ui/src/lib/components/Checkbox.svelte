<script lang="ts">
  import Check from '@lucide/svelte/icons/check';
  import type { HTMLInputAttributes } from 'svelte/elements';

  interface Props extends Omit<HTMLInputAttributes, 'type' | 'checked'> {
    label: string;
    checked?: boolean;
  }

  let { label, checked = $bindable(false), disabled, ...rest }: Props = $props();
</script>

<label class="checkbox" class:disabled>
  <span class="box">
    <input {...rest} type="checkbox" bind:checked {disabled} />
    <Check class="mark" size={12} strokeWidth={3} aria-hidden="true" />
  </span>
  <span>{label}</span>
</label>

<style>
  .checkbox {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    cursor: pointer;
  }

  .box {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  input {
    appearance: none;
    width: var(--space-4);
    height: var(--space-4);
    margin: 0;
    border: thin solid var(--color-border-hover);
    border-radius: var(--radius-sm);
    background: var(--color-bg);
    cursor: inherit;
    transition:
      background-color var(--duration-fast) var(--ease-out),
      border-color var(--duration-fast) var(--ease-out);
  }

  input:checked {
    background: var(--color-accent-solid);
    border-color: var(--color-accent-solid);
  }

  .box :global(.mark) {
    position: absolute;
    color: var(--color-on-accent);
    pointer-events: none;
    visibility: hidden;
  }

  input:checked + :global(.mark) {
    visibility: visible;
  }

  .disabled {
    cursor: not-allowed;
    color: var(--color-text-muted);
  }

  .disabled input {
    background: var(--color-element);
    border-color: var(--color-border-subtle);
  }

  .disabled :global(.mark) {
    color: var(--color-text-muted);
  }
</style>
