<script lang="ts" generics="T extends string">
  interface Option {
    value: T;
    label: string;
  }

  interface Props {
    options: Option[];
    value: T;
    /** Accessible name of the group. */
    label: string;
    onchange?: (value: T) => void;
  }

  let { options, value = $bindable(), label, onchange }: Props = $props();

  const buttons: HTMLButtonElement[] = [];

  function select(index: number) {
    const option = options[index];
    if (!option) return;
    value = option.value;
    buttons[index]?.focus();
    onchange?.(option.value);
  }

  // Radio group keyboard model: arrows move and select, Tab leaves the group.
  function onkeydown(event: KeyboardEvent, index: number) {
    if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey)
      return;
    const last = options.length - 1;
    const next: Partial<Record<string, number>> = {
      ArrowRight: index === last ? 0 : index + 1,
      ArrowDown: index === last ? 0 : index + 1,
      ArrowLeft: index === 0 ? last : index - 1,
      ArrowUp: index === 0 ? last : index - 1,
      Home: 0,
      End: last
    };
    const target = next[event.key];
    if (target === undefined) return;
    event.preventDefault();
    select(target);
  }
</script>

<div class="segmented" role="radiogroup" aria-label={label}>
  {#each options as option, index (option.value)}
    <button
      bind:this={buttons[index]}
      type="button"
      role="radio"
      aria-checked={option.value === value}
      tabindex={option.value === value ? 0 : -1}
      onclick={() => {
        select(index);
      }}
      onkeydown={(event) => {
        onkeydown(event, index);
      }}
    >
      {option.label}
    </button>
  {/each}
</div>

<style>
  .segmented {
    display: inline-flex;
    width: fit-content;
    gap: var(--space-0-5);
    padding: var(--space-0-5);
    background: var(--color-element);
    border-radius: var(--radius-md);
  }

  button {
    min-height: var(--space-8);
    padding: 0 var(--space-3);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
    cursor: pointer;
    transition:
      background-color var(--duration-fast) var(--ease-out),
      color var(--duration-fast) var(--ease-out);
  }

  button:hover {
    color: var(--color-text);
  }

  button[aria-checked='true'] {
    background: var(--color-bg);
    color: var(--color-text);
  }
</style>
