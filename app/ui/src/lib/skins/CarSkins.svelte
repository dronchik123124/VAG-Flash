<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { focus } from '#lib/ai/focus.svelte.ts';
  import { catalog } from '#lib/catalog.svelte.ts';
  import Button from '#lib/components/Button.svelte';
  import { commands, inTauri, type SkinView_Serialize as View } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import BookOpen from '@lucide/svelte/icons/book-open';
  import SkinEntry from './SkinEntry.svelte';

  let { train }: { train: string } = $props();

  let skins = $state<View[] | null>(null);
  const fitting = $derived(
    (skins ?? []).filter((s) => s.fit === 'same_release' || s.fit === 'unknown_release')
  );
  const otherRelease = $derived((skins ?? []).filter((s) => s.fit === 'other_release'));

  $effect(() => {
    const wanted = train;
    if (!inTauri || !catalog.info) return;
    let active = true;
    void commands.catalogSkins(wanted).then((found) => {
      if (active) skins = found;
    });
    return () => {
      active = false;
    };
  });

  function ownSkin() {
    focus.wantedGuide = 'skins/own-skin';
    void goto(resolve('/(app)/guides'));
  }
</script>

{#if skins}
  <details class="skins">
    <summary>{m['skins.title']()} ({fitting.length})</summary>
    <div class="body">
      {#if fitting.length}
        <ul>
          {#each fitting as view (view.skin.id)}<li><SkinEntry {view} /></li>{/each}
        </ul>
      {:else}
        <p>{m['skins.none']()}</p>
      {/if}
      {#if otherRelease.length}
        <details>
          <summary>{m['skins.other_release']()} ({otherRelease.length})</summary>
          <div class="body">
            <p>{m['skins.other_release_hint']()}</p>
            <ul>
              {#each otherRelease as view (view.skin.id)}<li><SkinEntry {view} /></li>{/each}
            </ul>
          </div>
        </details>
      {/if}
      <p class="muted">{m['skins.intro_body']()}</p>
      <div>
        <Button size="sm" variant="ghost" icon={BookOpen} onclick={ownSkin}>
          {m['skins.own']()}
        </Button>
      </div>
    </div>
  </details>
{/if}

<style>
  summary {
    cursor: pointer;
  }

  /* The way to close a long list stays in view. */
  .skins[open] > summary {
    position: sticky;
    top: calc(-1 * var(--page-padding));
    z-index: 1;
    padding-block: var(--space-2);
    background: var(--color-bg);
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin-top: var(--space-3);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    padding: var(--space-3);
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
  }

  p {
    margin: 0;
  }

  .muted {
    color: var(--color-text-muted);
  }
</style>
