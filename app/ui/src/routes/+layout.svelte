<script lang="ts">
  import '@fontsource-variable/inter';
  import '@fontsource/jetbrains-mono/400.css';
  import '@fontsource/jetbrains-mono/500.css';
  import '#lib/styles/tokens.css';
  import '#lib/styles/base.css';
  import '#lib/styles/print.css';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { updates } from '#lib/settings/updates.svelte.ts';
  import { start } from '#lib/start/start.svelte.ts';
  import { theme } from '#lib/theme.svelte.ts';
  import { onMount } from 'svelte';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  onMount(() => {
    void theme.sync();
    void i18n.sync();
    void start.sync();
    void catalog.sync();
    void updates.check();
  });
</script>

<!-- Message functions are not reactive; re-creating the tree re-renders every string in the new language. -->
{#key i18n.current}
  {@render children()}
{/key}
