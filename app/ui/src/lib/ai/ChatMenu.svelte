<script lang="ts">
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import { m } from '#lib/paraglide/messages.js';
  import Info from '@lucide/svelte/icons/info';
  import SquarePen from '@lucide/svelte/icons/square-pen';
  import { ai } from './ai.svelte.ts';
  import { assistant } from './assistant.svelte.ts';
  import { modelLabel } from './labels.ts';

  let about = $state(false);
</script>

{#if ai.ready}
  <Button size="sm" variant="ghost" icon={Info} onclick={() => (about = true)}>
    {m['agent.about']()}
  </Button>
  <Button
    size="sm"
    variant="ghost"
    icon={SquarePen}
    disabled={assistant.exchanges.length === 0 || assistant.busy}
    onclick={() => void assistant.clear()}
  >
    {m['agent.new']()}
  </Button>
{/if}

<Dialog
  open={about}
  title={m['agent.about_title']()}
  description={m['agent.about_can']()}
  onclose={() => (about = false)}
>
  <div class="about">
    <p>{m['agent.about_cannot']()}</p>
    <p>{m['ai.what_sent']()}</p>
    <p>{m['ai.cost_hint']()}</p>
    <p class="muted">
      {m['agent.about_model']({ model: modelLabel(assistant.model ?? ai.status?.model ?? '') })}
    </p>
  </div>
  {#snippet actions()}
    <Button onclick={() => (about = false)}>{m['common.close']()}</Button>
  {/snippet}
</Dialog>

<style>
  .about {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
