<script lang="ts">
  import { catalog } from '#lib/catalog.svelte.ts';
  import Page from '#lib/components/Page.svelte';
  import Select from '#lib/components/Select.svelte';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { commands, inTauri, type Procedure_Serialize as Guide } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { guideSteps } from '#lib/prepare/guides.ts';
  import StepsView from '#lib/prepare/StepsView.svelte';

  let guides = $state<Guide[]>([]);
  let expert = $state(false);
  let chosenFamily = $state('');
  let chosenGuide = $state('');
  let done = $state<string[]>([]);
  $effect(() => {
    if (!inTauri || !catalog.info) return;
    let active = true;
    void Promise.all([commands.catalogGuides(), commands.getExpertMode()]).then(([items, mode]) => {
      if (active) {
        guides = items;
        expert = mode;
      }
    });
    return () => {
      active = false;
    };
  });
  const locale = $derived(i18n.current);
  const families = $derived(
    catalog.families
      .filter((f) => f.supported || guides.some((g) => g.applies_to.families?.includes(f.id)))
      .map((f) => ({ value: f.id, label: f.name[locale] }))
  );
  const family = $derived(
    families.find((f) => f.value === chosenFamily)?.value ?? families[0]?.value ?? ''
  );
  const options = $derived(
    guides
      .filter((g) => !g.applies_to.families?.length || g.applies_to.families.includes(family))
      .map((g) => ({
        value: g.id,
        label: [g.title[locale], g.applies_to.trains?.join(', '), g.applies_to.brands?.join(', ')]
          .filter(Boolean)
          .join(' · ')
      }))
  );
  const selected = $derived(options.find((o) => o.value === chosenGuide) ?? options[0]);
  const guide = $derived(guides.find((g) => g.id === selected?.value));
  const steps = $derived(guide ? guideSteps(guides, guide, family, locale, expert) : []);
</script>

<Page title={m['nav.guides']()} subtitle={m['guides.reference']()}>
  {#if selected && family}
    <Select
      label={m['guides.family']()}
      value={family}
      options={families}
      onchange={(value: string) => {
        chosenFamily = value;
        chosenGuide = '';
        done = [];
      }}
    />
    <Select
      label={m['guides.procedure']()}
      value={selected.value}
      {options}
      onchange={(value: string) => {
        chosenGuide = value;
        done = [];
      }}
    />
    {#key family + selected.value}
      <StepsView
        {steps}
        {done}
        title={selected.label}
        ontoggle={(key: string) => {
          done = [...done, key];
        }}
      />
    {/key}
  {:else}
    <p>{m['guides.empty_title']()}</p>
  {/if}
</Page>
