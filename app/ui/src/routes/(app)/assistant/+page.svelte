<script lang="ts">
  import { assistant } from '#lib/ai/assistant.svelte.ts';
  import AssistantChat from '#lib/ai/AssistantChat.svelte';
  import ChatMenu from '#lib/ai/ChatMenu.svelte';
  import { m } from '#lib/paraglide/messages.js';
  import { onMount } from 'svelte';

  // The page is the panel at full size; both at once would be the same chat twice.
  onMount(() => {
    assistant.panel = false;
  });
</script>

<svelte:head>
  <title>{m['nav.assistant']()} - {m.app_name()}</title>
</svelte:head>

<div class="page">
  <header>
    <h1>{m['nav.assistant']()}</h1>
    <ChatMenu />
  </header>
  <AssistantChat />
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    max-width: var(--reading-max-width);
    height: 100%;
    margin-inline: auto;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  h1 {
    flex: 1;
    font-size: var(--font-size-xl);
    line-height: var(--line-height-xl);
    font-weight: var(--weight-semibold);
  }
</style>
