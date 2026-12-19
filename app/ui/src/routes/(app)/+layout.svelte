<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { updates } from '#lib/settings/updates.svelte.ts';
  import Badge from '#lib/components/Badge.svelte';
  import Tooltip from '#lib/components/Tooltip.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import {
    mainSections,
    sections,
    settingsSection,
    shortcutSection,
    type Section
  } from '#lib/sections.ts';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  const isMac = /Mac|iPhone|iPad/.test(navigator.userAgent);

  function isActive(route: string) {
    return page.route.id === route || page.route.id?.startsWith(`${route}/`) === true;
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || document.querySelector('[aria-modal="true"]')) return;
    const index = shortcutSection(event, isMac);
    const section = index === undefined ? undefined : sections[index];
    if (!section) return;
    event.preventDefault();
    void goto(resolve(section.route));
  }
</script>

<svelte:window {onkeydown} />

{#snippet link(section: Section)}
  {@const Icon = section.icon}
  <a
    href={resolve(section.route)}
    class:active={isActive(section.route)}
    aria-current={isActive(section.route) ? 'page' : undefined}
  >
    <Icon size={20} strokeWidth={1.75} aria-hidden="true" />
    <span>{section.label()}</span>
  </a>
{/snippet}

<div class="shell">
  <a class="skip" href="#content">{m['nav.skip']()}</a>
  <nav aria-label={m['nav.label']()}>
    <div class="brand">{m.app_name()}</div>
    <ul>
      {#each mainSections as section (section.route)}
        <li>{@render link(section)}</li>
      {/each}
    </ul>
    <ul class="bottom">
      {#if catalog.info?.origin === 'development'}
        <li class="catalog-mark">
          <Tooltip text={m['catalog.development_hint']()}>
            {#snippet children(trigger)}
              <!-- Focusable so keyboard users can reach the explanation. -->
              <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
              <span tabindex="0" {...trigger}>
                <Badge tone="warning">{m['catalog.development']()}</Badge>
              </span>
            {/snippet}
          </Tooltip>
        </li>
      {/if}
      {#if updates.version}
        <li>
          <Badge tone="success">{m['updates.available']({ version: updates.version })}</Badge>
        </li>
      {/if}
      <li>{@render link(settingsSection)}</li>
    </ul>
  </nav>
  <main id="content" tabindex="-1">
    {@render children()}
  </main>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    height: 100vh;
  }

  .skip {
    position: absolute;
    z-index: 1;
    top: var(--space-2);
    left: var(--space-2);
    padding: var(--space-2) var(--space-3);
    background: var(--color-bg);
    transform: translateY(-200%);
  }

  .skip:focus {
    transform: none;
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-4) var(--space-3);
    background: var(--color-bg-subtle);
    border-right: thin solid var(--color-border-subtle);
    overflow-y: auto;
  }

  .brand {
    padding: var(--space-1) var(--space-3) var(--space-4);
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .bottom {
    margin-top: auto;
  }

  .catalog-mark {
    padding: var(--space-1) var(--space-3);
  }

  a {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: var(--space-8);
    padding: var(--space-1) var(--space-3);
    border-radius: var(--radius-md);
    color: var(--color-text-muted);
    font-weight: var(--weight-medium);
    text-decoration: none;
    transition:
      background-color var(--duration-fast) var(--ease-out),
      color var(--duration-fast) var(--ease-out);
  }

  a:hover {
    background: var(--color-element-hover);
    color: var(--color-text);
  }

  a.active {
    background: var(--color-element-active);
    color: var(--color-text);
  }

  main {
    padding: var(--space-8);
    overflow-y: auto;
  }

  @media (width < 1100px) {
    main {
      padding: var(--space-6);
    }
  }

  /* The shell scrolls inside a fixed-height grid; on paper the page must flow. */
  @media print {
    .shell {
      display: block;
      height: auto;
    }

    nav {
      display: none;
    }

    main {
      padding: 0;
      overflow: visible;
    }
  }
</style>
