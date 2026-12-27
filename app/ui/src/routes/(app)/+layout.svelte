<script lang="ts">
  import { afterNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { assistant } from '#lib/ai/assistant.svelte.ts';
  import AssistantChat from '#lib/ai/AssistantChat.svelte';
  import ChatMenu from '#lib/ai/ChatMenu.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import IconButton from '#lib/components/IconButton.svelte';
  import { updates } from '#lib/settings/updates.svelte.ts';
  import Badge from '#lib/components/Badge.svelte';
  import Tooltip from '#lib/components/Tooltip.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { events, inTauri } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { mainSections, settingsSection, shortcutSection, type Section } from '#lib/sections.ts';
  import { start } from '#lib/start/start.svelte.ts';
  import X from '@lucide/svelte/icons/x';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  const isMac = /Mac|iPhone|iPad/.test(navigator.userAgent);

  function isActive(route: string) {
    return page.route.id === route || page.route.id?.startsWith(`${route}/`) === true;
  }

  let content = $state<HTMLElement>();
  afterNavigate(({ from, to }) => {
    if (from?.url.pathname !== to?.url.pathname) content?.scrollTo({ top: 0 });
  });

  let closeBlocked = $state(false);
  $effect(() => {
    if (!inTauri) return;
    const listening = events.closeBlocked.listen(() => {
      closeBlocked = true;
    });
    return () => {
      void listening.then((stop) => {
        stop();
      });
    };
  });

  const panel = $derived(assistant.panel && page.route.id !== '/(app)/assistant');

  function onkeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || document.querySelector('[aria-modal="true"]')) return;
    const section = shortcutSection(event, isMac, start.hidden);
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

<div class="shell" class:with-panel={panel}>
  <a class="skip" href="#content">{m['nav.skip']()}</a>
  <nav aria-label={m['nav.label']()}>
    <div class="brand">{m.app_name()}</div>
    <ul>
      {#each mainSections(start.hidden) as section (section.route)}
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
  <main id="content" tabindex="-1" bind:this={content}>
    {@render children()}
  </main>
  <Dialog
    open={closeBlocked}
    title={m['quit.blocked_title']()}
    description={m['quit.blocked_body']()}
    onclose={() => (closeBlocked = false)}
  />
  {#if panel}
    <aside aria-label={m['nav.assistant']()} data-print="hide">
      <header>
        <h2>{m['nav.assistant']()}</h2>
        <ChatMenu />
        <IconButton
          icon={X}
          size="sm"
          label={m['common.close']()}
          onclick={() => (assistant.panel = false)}
        />
      </header>
      <AssistantChat />
    </aside>
  {/if}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    height: 100vh;
  }

  .with-panel {
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr) var(--panel-width);
  }

  aside {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-height: 0;
    padding: var(--space-4);
    border-left: thin solid var(--color-border-subtle);
    background: var(--color-bg-subtle);
  }

  aside header {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }

  aside h2 {
    flex: 1;
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  /* Beside the panel the page would be too narrow to use, so it goes over the page. */
  @media (width < 1280px) {
    .with-panel {
      grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    }

    aside {
      position: fixed;
      inset-block: 0;
      right: 0;
      width: var(--panel-width);
      box-shadow: var(--shadow-overlay);
    }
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
    /* Read by headings that stick to the top edge while the page scrolls. */
    --page-padding: var(--space-8);

    padding: var(--page-padding);
    overflow-y: auto;
  }

  @media (width < 1100px) {
    main {
      --page-padding: var(--space-6);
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
