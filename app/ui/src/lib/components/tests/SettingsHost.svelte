<script lang="ts">
  import { i18n } from '#lib/i18n.svelte.ts';
  import Settings from '../../../routes/(app)/settings/+page.svelte';
</script>

{#key i18n.current}
  <Settings />
{/key}
