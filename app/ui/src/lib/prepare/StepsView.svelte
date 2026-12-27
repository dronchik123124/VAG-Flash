<script lang="ts">
  import { assistant } from '#lib/ai/assistant.svelte.ts';
  import { focus } from '#lib/ai/focus.svelte.ts';
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { openExternal } from '#lib/external.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { commands, inTauri, type StepView_Serialize as StepView } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ChevronLeft from '@lucide/svelte/icons/chevron-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Clock from '@lucide/svelte/icons/clock';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import LifeBuoy from '@lucide/svelte/icons/life-buoy';
  import Printer from '@lucide/svelte/icons/printer';
  import { untrack } from 'svelte';
  import { partLabel, stepKindLabel } from './labels.ts';
  import { firstOpenStep, moveStep, safeLink, splitSteps } from './wizard.ts';

  interface Props {
    steps: StepView[];
    done: string[];
    title: string;
    ontoggle: (key: string, done: boolean) => void;
    /** Set for the steps of a job: offers help with the step on screen. */
    help?: boolean;
  }

  let { steps: all, done, title, ontoggle, help = false }: Props = $props();

  const parts = $derived(splitSteps(all));
  const steps = $derived(parts.main);

  let index = $state(
    untrack(() =>
      firstOpenStep(
        steps.map((s) => s.key),
        done
      )
    )
  );
  const step = $derived(steps[Math.min(index, steps.length - 1)]);
  const procedure = $derived(step?.procedure);
  // The advice may come from a shared recovery guide, so it cannot be tied to
  // the procedure on screen; its title says what it is about.
  const { trouble } = $derived(parts);
  const mixed = $derived(new Set(trouble.map((s) => s.procedure)).size > 1);

  $effect(() => {
    focus.stepKey = step?.key ?? null;
    return () => {
      focus.stepKey = null;
    };
  });
  const qr = $derived(
    inTauri && procedure ? commands.catalogGuideQr(procedure, i18n.current).catch(() => null) : null
  );
  const doneCount = $derived(steps.filter((s) => done.includes(s.key)).length);
  const last = $derived(index >= steps.length - 1);

  // Moving on means the step was done; going back never undoes it.
  function markDone() {
    if (step && !done.includes(step.key)) ontoggle(step.key, true);
  }

  function go(next: number) {
    const target = Math.min(steps.length - 1, Math.max(0, next));
    if (target > index) markDone();
    index = target;
  }

  function forward() {
    if (last) markDone();
    else go(index + 1);
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey)
      return;
    // Keys typed into a control belong to that control.
    const target = event.target as HTMLElement | null;
    if (target?.closest('input, select, textarea')) return;
    if (['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      event.preventDefault();
      const next = moveStep(index, steps.length, event.key);
      if (next === index && last && event.key === 'ArrowRight') {
        markDone();
      } else {
        go(next);
      }
    }
  }

  function minutes(value: number): string {
    return m['steps.duration']({ minutes: String(value) });
  }
</script>

<!-- The whole step area takes arrow keys, so it is focusable. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<section class="steps" aria-label={title} tabindex="0" {onkeydown} data-print="hide">
  <div class="top">
    <ProgressBar
      label={m['steps.progress']({ done: String(doneCount), total: String(steps.length) })}
      value={doneCount}
      max={Math.max(1, steps.length)}
    />
    <Button
      size="sm"
      icon={Printer}
      onclick={() => {
        window.print();
      }}
    >
      {m['steps.print']()}
    </Button>
  </div>

  {#if step}
    <article class="step" aria-live="polite" aria-label={step.text}>
      <div class="meta">
        <span class="count">
          {m['steps.position']({ index: String(index + 1), total: String(steps.length) })}
        </span>
        <span>{step.procedure_title}</span>
        {#if step.part !== 'steps'}
          <Badge tone="warning">{partLabel(step.part)}</Badge>
        {/if}
        <Badge>{stepKindLabel(step.kind)}</Badge>
        {#if step.duration}
          <span class="duration">
            <Clock size={14} aria-hidden="true" />{minutes(step.duration)}
          </span>
        {/if}
      </div>

      {#if step.kind === 'warning'}
        <Alert tone="warning" title={step.text}>
          {#if step.detail}<p>{step.detail}</p>{/if}
        </Alert>
      {:else}
        <p class="text">{step.text}</p>
        {#if step.detail}
          <p class="detail">{step.detail}</p>
        {/if}
      {/if}

      {#if step.menu.length > 0}
        <ol class="menu" aria-label={m['steps.menu_path']()}>
          {#each step.menu as item, i (i)}
            <li>
              {#if i > 0}<ChevronRight size={14} aria-hidden="true" />{/if}
              <span>{item}</span>
            </li>
          {/each}
        </ol>
      {/if}

      {#if step.sources.length > 0}
        <div class="sources">
          <span class="label">{m['steps.sources']()}</span>
          {#each step.sources.filter(safeLink) as url (url)}
            <button type="button" class="link" onclick={() => void openExternal(url)}>
              <ExternalLink size={14} aria-hidden="true" />
              <span>{new URL(url).hostname}</span>
            </button>
          {/each}
        </div>
      {/if}

      {#if qr}
        {#await qr then code}
          {#if code}
            <details>
              <summary>{m['steps.qr']()}</summary>
              <div><img src={code.image} alt={m['steps.qr']()} /></div>
              <button type="button" class="link" onclick={() => void openExternal(code.url)}>
                <ExternalLink size={14} aria-hidden="true" />
                <span>{code.url}</span>
              </button>
            </details>
          {/if}
        {/await}
      {/if}

      {#if trouble.length > 0}
        <details>
          <summary>{m['steps.trouble']()}</summary>
          <ul class="trouble">
            {#each trouble as s (s.key)}
              <li>
                {#if mixed}<p class="hint">{s.procedure_title}</p>{/if}
                <p>{s.text}</p>
                {#if s.detail}<p class="detail">{s.detail}</p>{/if}
                {#if s.menu.length > 0}<p class="path">{s.menu.join(' › ')}</p>{/if}
              </li>
            {/each}
          </ul>
        </details>
      {/if}

      {#if help}
        <div>
          <Button
            size="sm"
            variant="ghost"
            icon={LifeBuoy}
            onclick={() => {
              assistant.ask(m['agent.ask_step']());
            }}
          >
            {m['steps.problem']()}
          </Button>
        </div>
      {/if}
    </article>

    <div class="nav">
      <Button
        icon={ChevronLeft}
        disabled={index === 0}
        onclick={() => {
          go(index - 1);
        }}
      >
        {m['steps.previous']()}
      </Button>
      <span class="hint">{m['steps.keyboard_hint']()}</span>
      <Button variant="primary" disabled={last && doneCount === steps.length} onclick={forward}>
        {last ? m['steps.finish']() : m['steps.next']()}
      </Button>
    </div>
  {/if}
</section>

<!-- Paper gets every step at once, with boxes to tick by hand. -->
<div class="print">
  <h2>{title}</h2>
  <ol>
    {#each all as s (s.key)}
      <li data-print="keep">
        <p class="print-meta">
          {s.procedure_title}{s.part !== 'steps' ? ` · ${partLabel(s.part)}` : ''}{s.duration
            ? ` · ${minutes(s.duration)}`
            : ''}
        </p>
        <p class="print-text">{s.text}</p>
        {#if s.detail}<p>{s.detail}</p>{/if}
        {#if s.menu.length > 0}<p class="print-menu">{s.menu.join(' › ')}</p>{/if}
        {#each s.sources.filter(safeLink) as url (url)}
          <p class="print-source">{url}</p>
        {/each}
      </li>
    {/each}
  </ol>
</div>

<style>
  .steps {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }

  .top {
    display: flex;
    align-items: end;
    gap: var(--space-4);
  }

  .top > :global(:first-child) {
    flex: 1;
  }

  .step {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-6);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
    background: var(--color-bg);
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .count {
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
  }

  .duration {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  p {
    margin: 0;
  }

  .text {
    font-size: var(--font-size-lg);
    line-height: var(--line-height-lg);
    font-weight: var(--weight-medium);
  }

  .detail {
    color: var(--color-text-muted);
  }

  .menu {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1);
    margin: 0;
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
    list-style: none;
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .menu li {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .trouble {
    display: grid;
    gap: var(--space-3);
    margin: var(--space-3) 0 0;
    padding-left: var(--space-5);
  }

  .path {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .sources {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .label,
  .hint {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .link {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0;
    border: none;
    background: none;
    color: var(--color-accent-text);
    font: inherit;
    cursor: pointer;
  }

  .link:hover {
    text-decoration: underline;
  }

  .nav {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
  }

  .print {
    display: none;
  }

  @media print {
    .print {
      display: block;
    }

    .print ol {
      padding-left: var(--space-6);
    }

    .print li {
      margin-bottom: var(--space-4);
    }

    .print-meta,
    .print-source {
      color: var(--color-text-muted);
      font-size: var(--font-size-sm);
    }

    .print-text {
      font-weight: var(--weight-medium);
    }

    .print-menu {
      font-family: var(--font-mono);
    }
  }
</style>
