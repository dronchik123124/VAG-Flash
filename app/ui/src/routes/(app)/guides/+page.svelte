<script lang="ts">
  import { afterNavigate } from '$app/navigation';
  import { focus } from '#lib/ai/focus.svelte.ts';
  import { catalog } from '#lib/catalog.svelte.ts';
  import Button from '#lib/components/Button.svelte';
  import Card from '#lib/components/Card.svelte';
  import Page from '#lib/components/Page.svelte';
  import Select from '#lib/components/Select.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { openExternal } from '#lib/external.ts';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { brandLabel } from '#lib/garage/labels.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import {
    commands,
    inTauri,
    type HelpResults_Serialize as Results,
    type Procedure_Serialize as Guide,
    type Term_Serialize as Term
  } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { guideSteps, guideTopics } from '#lib/prepare/guides.ts';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import StepsView from '#lib/prepare/StepsView.svelte';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { onMount } from 'svelte';

  let guides = $state<Guide[]>([]);
  let terms = $state<Term[]>([]);
  let expert = $state(false);
  /** Empty once the user says they do not know; null until they choose. */
  let chosenFamily = $state<string | null>(null);
  let opened = $state<string | null>(null);
  let done = $state<string[]>([]);
  let query = $state('');
  let results = $state<Results | null>(null);

  onMount(() => {
    void garage.load();
    return () => {
      focus.guideId = null;
    };
  });

  $effect(() => {
    if (!inTauri || !catalog.info) return;
    let active = true;
    void Promise.all([
      commands.catalogGuides(),
      commands.catalogGlossary(),
      commands.getExpertMode()
    ]).then(([items, words, mode]) => {
      if (!active) return;
      guides = items;
      terms = words;
      expert = mode;
    });
    return () => {
      active = false;
    };
  });

  // The assistant and the skins page say which guide to land on.
  $effect(() => {
    if (focus.wantedGuide === null) return;
    open(focus.wantedGuide);
    focus.wantedGuide = null;
  });

  // The Guides link pressed again while reading a guide leads back to the list.
  afterNavigate(({ from, to }) => {
    if (from && from.route.id === to?.route.id && focus.wantedGuide === null) close();
  });

  const locale = $derived(i18n.current);
  const car = $derived(garage.cars.find((c) => c.id === prepare.carId) ?? garage.cars[0]);
  let carFamily = $state('');
  $effect(() => {
    const train = car?.train;
    if (!inTauri || !train) return;
    let active = true;
    void commands.decodeTrain(train).then((unit) => {
      if (active && unit.status === 'ok') carFamily = unit.data.family;
    });
    return () => {
      active = false;
    };
  });

  const families = $derived(
    catalog.families
      .filter((f) => f.supported || guides.some((g) => g.applies_to.families?.includes(f.id)))
      .map((f) => ({ value: f.id, label: f.name[locale] }))
  );
  const family = $derived(
    families.some((f) => f.value === (chosenFamily ?? carFamily)) ? (chosenFamily ?? carFamily) : ''
  );
  const fitting = $derived(
    guides.filter(
      (g) => !family || !g.applies_to.families?.length || g.applies_to.families.includes(family)
    )
  );
  const topics = $derived(guideTopics(fitting));
  const guide = $derived(guides.find((g) => g.id === opened));
  // A guide opened from elsewhere can be for another kind of unit than the chosen one.
  const guideFamily = $derived(
    family && guide?.applies_to.families?.length && !guide.applies_to.families.includes(family)
      ? (guide.applies_to.families[0] ?? family)
      : family
  );
  const steps = $derived(
    guide
      ? guideSteps(
          guides,
          guide,
          guideFamily,
          locale,
          expert,
          guideFamily && guideFamily === carFamily ? car?.train : undefined,
          (id) => families.find((f) => f.value === id)?.label ?? id
        )
      : []
  );
  const found = $derived(
    (results?.guides ?? []).flatMap((id) => guides.find((g) => g.id === id) ?? [])
  );

  $effect(() => {
    const text = query.trim();
    if (text.length < 3) {
      results = null;
      return;
    }
    if (!inTauri) return;
    let active = true;
    const timer = setTimeout(() => {
      void commands.helpSearch(text, null).then((answer) => {
        if (active) results = answer;
      });
    }, 200);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  });

  function open(id: string) {
    opened = id;
    done = [];
    focus.guideId = id;
  }

  function close() {
    opened = null;
    focus.guideId = null;
  }

  function audience(g: Guide): string {
    return [g.applies_to.trains?.join(', '), g.applies_to.brands?.map(brandLabel).join(', ')]
      .filter(Boolean)
      .join(' · ');
  }
</script>

{#snippet entry(g: Guide)}
  <li>
    <button
      type="button"
      onclick={() => {
        open(g.id);
      }}
    >
      <span>{g.title[locale]}</span>
      {#if audience(g)}<span class="muted">{audience(g)}</span>{/if}
    </button>
  </li>
{/snippet}

{#snippet word(t: Term)}
  <div>
    <dt>{t.term[locale]}</dt>
    <dd>
      {t.text[locale]}
      {#if t.guide && guides.some((g) => g.id === t.guide)}
        {@const id = t.guide}
        <Button
          size="sm"
          variant="ghost"
          onclick={() => {
            open(id);
          }}
        >
          {m['guides.show_how']()}
        </Button>
      {/if}
    </dd>
  </div>
{/snippet}

<Page title={m['nav.guides']()} subtitle={m['guides.reference']()}>
  {#if guide}
    <div data-print="hide">
      <Button size="sm" variant="ghost" icon={ArrowLeft} onclick={close}>
        {m['guides.back']()}
      </Button>
    </div>
    {#key guideFamily + guide.id}
      <StepsView
        {steps}
        {done}
        title={guide.title[locale]}
        ontoggle={(key: string, on: boolean) => {
          done = on ? [...done, key] : done.filter((k) => k !== key);
        }}
      />
    {/key}
  {:else if guides.length}
    <div class="find">
      <TextField
        label={m['guides.search']()}
        hint={m['guides.search_hint']()}
        type="search"
        autocomplete="off"
        bind:value={query}
      />
      <Select
        label={m['guides.family']()}
        value={family}
        options={[{ value: '', label: m['guides.family_unknown']() }, ...families]}
        onchange={(value: string) => {
          chosenFamily = value;
        }}
      />
    </div>

    {#if results}
      <div aria-live="polite" class="stack">
        {#if !found.length && !results.problems.length && !results.terms.length}
          <p>{m['guides.nothing_found']()}</p>
        {/if}
        {#each results.problems as problem (problem.id)}
          <Card title={problem.symptom[locale]}>
            <p>{m['guides.cause']()}: {problem.cause[locale]}</p>
            <p>{m['guides.fix']()}: {problem.fix[locale]}</p>
            <div class="links">
              {#each problem.sources as source, i (source.url)}
                <Button
                  size="sm"
                  variant="ghost"
                  icon={ExternalLink}
                  onclick={() => void openExternal(source.url)}
                >
                  {m['garage.where_source']({ number: String(i + 1) })}
                </Button>
              {/each}
            </div>
          </Card>
        {/each}
        {#if found.length}
          <ul>
            {#each found as g (g.id)}{@render entry(g)}{/each}
          </ul>
        {/if}
        {#if results.terms.length}
          <dl>
            {#each results.terms as t (t.id)}{@render word(t)}{/each}
          </dl>
        {/if}
      </div>
    {:else}
      {#each topics as topic (topic.id)}
        <section aria-labelledby={`topic-${topic.id}`}>
          <h2 id={`topic-${topic.id}`}>{m[`guides.topic_${topic.id}`]()}</h2>
          <ul>
            {#each topic.guides as g (g.id)}{@render entry(g)}{/each}
          </ul>
        </section>
      {/each}
      {#if terms.length}
        <section aria-labelledby="glossary">
          <h2 id="glossary">{m['guides.glossary']()}</h2>
          <dl>
            {#each terms as t (t.id)}{@render word(t)}{/each}
          </dl>
        </section>
      {/if}
    {/if}
  {:else}
    <p>{m['guides.empty_title']()}</p>
  {/if}
</Page>

<style>
  .find {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    gap: var(--space-4);
    align-items: start;
  }

  section,
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(calc(var(--space-16) * 4), 1fr));
    gap: var(--space-2);
    padding: 0;
    list-style: none;
  }

  li button {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    width: 100%;
    height: 100%;
    padding: var(--space-3);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
    background: var(--color-bg);
    color: var(--color-text);
    font: inherit;
    text-align: start;
    cursor: pointer;
  }

  li button:hover {
    background: var(--color-element);
  }

  dl {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    max-width: var(--reading-max-width);
  }

  dt {
    font-weight: var(--weight-medium);
  }

  dd,
  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
</style>
