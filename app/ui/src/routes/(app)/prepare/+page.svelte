<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { stateText } from '#lib/garage/availability.ts';
  import FirmwareDetails from '#lib/garage/FirmwareDetails.svelte';
  import PackageInfo from '#lib/garage/PackageInfo.svelte';
  import Checkbox from '#lib/components/Checkbox.svelte';
  import EmptyState from '#lib/components/EmptyState.svelte';
  import Page from '#lib/components/Page.svelte';
  import Stepper from '#lib/components/Stepper.svelte';
  import { formatDateTime } from '#lib/drives/bytes.ts';
  import { drives } from '#lib/drives/drives.svelte.ts';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import Select from '#lib/components/Select.svelte';
  import { localized } from '#lib/prepare/wizard.ts';
  import { formatBytes } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { browserImport } from '#lib/library/browserImport.svelte.ts';
  import DownloadStep from '#lib/prepare/DownloadStep.svelte';
  import LogoPicker from '#lib/prepare/LogoPicker.svelte';
  import DriveCard from '#lib/prepare/DriveCard.svelte';
  import { goalHint, goalLabel, wizardStepLabel } from '#lib/prepare/labels.ts';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import Journey from '#lib/prepare/Journey.svelte';
  import Installation from '#lib/prepare/Installation.svelte';
  import RecipePanel from '#lib/prepare/RecipePanel.svelte';
  import ReportDialog from '#lib/prepare/ReportDialog.svelte';
  import StepsView from '#lib/prepare/StepsView.svelte';
  import { ai } from '#lib/ai/ai.svelte.ts';
  import { Chat } from '#lib/ai/chat.svelte.ts';
  import ChatPanel from '#lib/ai/ChatPanel.svelte';
  import ExplainPanel from '#lib/ai/ExplainPanel.svelte';
  import Card from '#lib/components/Card.svelte';
  import type { StepView_Serialize as StepView } from '#lib/ipc/index.ts';
  import { commands, unwrap } from '#lib/ipc/index.ts';
  import MessageSquare from '@lucide/svelte/icons/message-square';
  import X from '@lucide/svelte/icons/x';
  import { hasDeferred, stepStates, WIZARD_STEPS } from '#lib/prepare/wizard.ts';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import ArrowRight from '@lucide/svelte/icons/arrow-right';
  import CarIcon from '@lucide/svelte/icons/car';
  import Flag from '@lucide/svelte/icons/flag';
  import Play from '@lucide/svelte/icons/play';
  import Plus from '@lucide/svelte/icons/plus';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Send from '@lucide/svelte/icons/send';
  import { onDestroy, onMount } from 'svelte';

  let reporting = $state<string | null>(null);
  /** The side panel next to the steps: questions, or help with one step. */
  let side = $state<{ kind: 'chat' } | { kind: 'problem'; step: StepView } | null>(null);
  let chat = $state<Chat | null>(null);
  /** The job the assistant was given; the next firmware stage is another job. */
  let chatJob: string | null = null;

  onDestroy(() => void chat?.end());

  function dropChat() {
    void chat?.end();
    chat = null;
    chatJob = null;
  }

  // Moving to the next stage, or to another job, must not keep answering
  // from the previous job's recipe.
  let shownJob: string | null = null;
  $effect(() => {
    const id = prepare.job?.id ?? null;
    if (id === shownJob) return;
    shownJob = id;
    side = null;
    if (chat && chatJob !== id) dropChat();
  });

  async function openChat(jobId: string) {
    side = { kind: 'chat' };
    if (chat && chatJob === jobId) return;
    dropChat();
    const next = new Chat(async () =>
      unwrap(await commands.assistantStart(jobId, null, i18n.current))
    );
    chat = next;
    chatJob = jobId;
    await next.start();
  }

  function closeSide() {
    side = null;
  }

  // Goals depend on the unit and on expert mode; reload when either changes.
  let goalsLoadedFor = '';
  $effect(() => {
    if (prepare.step !== 'goals') {
      goalsLoadedFor = '';
      return;
    }
    const key = JSON.stringify([
      prepare.carId,
      prepare.expert,
      catalog.info?.version,
      i18n.current,
      car?.updated
    ]);
    if (key === goalsLoadedFor) return;
    goalsLoadedFor = key;
    void prepare.loadGoals();
  });

  onMount(async () => {
    void ai.load();
    void garage.load();
    void drives.load();
    await prepare.load();
  });

  const stepper = $derived(
    stepStates(prepare.step).map((state, i) => ({
      label: wizardStepLabel(WIZARD_STEPS[i] ?? 'unit'),
      state
    }))
  );

  let logosReady = $state(false);
  const manualLogos = $derived(prepare.job?.recipe.packages.some((p) => p.manual_logos));
  const job = $derived(prepare.job);
  const car = $derived(garage.cars.find((c) => c.id === prepare.carId) ?? null);

  $effect(() => {
    if (prepare.step === 'steps' && prepare.job) void prepare.loadSteps(i18n.current);
  });

  async function toRecipe() {
    if (await prepare.plan()) prepare.step = 'recipe';
  }

  function carName(id: string): string {
    return garage.cars.find((c) => c.id === id)?.name ?? m['drives.backup_unknown_car']();
  }

  function startOver() {
    dropChat();
    side = null;
    prepare.reset();
    void prepare.load();
  }
</script>

<Page title={m['nav.prepare']()} subtitle={m['prepare.subtitle']()}>
  <div data-print="hide">
    <Stepper label={m['prepare.stepper']()} steps={stepper} />
  </div>

  {#if prepare.error}
    <div data-print="hide">
      <Alert tone="danger" title={errorMessage(prepare.error.code, prepare.error.params)} />
    </div>
  {/if}

  {#if job?.journey}
    {@const j = job.journey}
    <Journey
      train={j.initial_train}
      mu={j.initial_mu}
      route={j.route}
      unpacked={job.unpacked}
      confirmed={j.completed.length + Number(j.confirmed)}
      stopped={job.outcome === 'cancelled' || job.outcome === 'failed'}
      bytes={job.recipe.drives.find((d) => d.roles.includes('firmware'))?.required_size ?? 0}
    />
  {:else if prepare.step === 'recipe' && prepare.recipe?.firmware_target && prepare.capabilities?.route.length && car}
    <Journey train={car.train} mu={car.mu_version} route={prepare.capabilities.route} />
  {/if}

  {#if prepare.step === 'unit'}
    {#if garage.loaded && garage.cars.length === 0}
      <EmptyState
        icon={CarIcon}
        title={m['prepare.empty_title']()}
        body={m['prepare.empty_body']()}
      >
        {#snippet action()}
          <Button
            variant="primary"
            icon={Plus}
            onclick={() => void goto(resolve('/(app)/garage/new'))}
          >
            {m['prepare.add_car']()}
          </Button>
        {/snippet}
      </EmptyState>
    {:else}
      {#if prepare.unfinishedJobs.length > 0}
        <section class="block" aria-labelledby="unfinished">
          <h2 id="unfinished">{m['prepare.unfinished_title']()}</h2>
          <ul class="choices">
            {#each prepare.unfinishedJobs as item (item.id)}
              <li>
                <button type="button" class="choice" onclick={() => void prepare.resume(item.id)}>
                  <span class="name">{carName(item.car_id)}</span>
                  <span class="muted">
                    {item.goals.map(goalLabel).join(', ')} · {formatDateTime(
                      item.created,
                      i18n.current
                    )}
                  </span>
                </button>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      <section class="block" aria-labelledby="unit-title">
        <h2 id="unit-title">{m['prepare.unit_title']()}</h2>
        <ul class="choices">
          {#each garage.cars as item (item.id)}
            <li>
              <button
                type="button"
                class="choice"
                aria-pressed={prepare.carId === item.id}
                onclick={() => {
                  prepare.chooseCar(item.id);
                }}
              >
                <span class="name">{item.name}</span>
                <span class="muted mono">{item.train}</span>
              </button>
            </li>
          {/each}
        </ul>
        <div class="actions">
          <Button
            variant="ghost"
            icon={Plus}
            onclick={() => void goto(resolve('/(app)/garage/new'))}
          >
            {m['prepare.add_car']()}
          </Button>
          <span class="spacer"></span>
          <Button
            variant="primary"
            icon={ArrowRight}
            disabled={prepare.carId === null}
            onclick={() => (prepare.step = 'goals')}
          >
            {m['prepare.next']()}
          </Button>
        </div>
      </section>
    {/if}
  {:else if prepare.step === 'goals'}
    <section class="block" aria-labelledby="goals-title">
      <h2 id="goals-title">
        {car ? m['prepare.goals_title_car']({ car: car.name }) : m['prepare.goals_title']()}
      </h2>
      {#if prepare.capabilities?.notice}
        <Alert tone="info" title={localized(prepare.capabilities.notice, i18n.current)} />
      {/if}
      {#if prepare.alpineFirmwareUnavailable}
        <Alert tone="info" title={m['prepare.alpine_unavailable']()} />
      {/if}
      {#if prepare.goalsBlocked}
        <Alert
          tone="info"
          title={errorMessage(prepare.goalsBlocked.code, prepare.goalsBlocked.params)}
        />
        <Button size="sm" onclick={() => void prepare.loadGoals()}>
          {m['availability.retry']()}
        </Button>
      {:else if prepare.goalOptions === null}
        <p role="status">{m['availability.checking']()}</p>
      {:else if !prepare.capabilities?.cards.length}
        <Alert tone="info" title={m['prepare.goals_none']()} />
      {/if}
      <ul class="goals">
        {#each prepare.capabilities?.cards ?? [] as card (card.goal)}
          {@const goal = card.goal}
          {@const enabled = prepare.goalOptions?.includes(goal)}
          {@const packageId = goal === 'maps' ? prepare.mapId : card.package?.id}
          {@const interrupted =
            enabled && packageId && car
              ? prepare.interruptedJob(
                  car.train,
                  packageId,
                  goal === 'firmware' ? (prepare.capabilities?.route[0]?.train ?? null) : null
                )
              : undefined}
          <li class="goal">
            <Checkbox
              label={goalLabel(goal)}
              disabled={!enabled || prepare.planning}
              checked={prepare.goals.includes(goal)}
              onchange={(e: Event & { currentTarget: HTMLInputElement }) => {
                prepare.setGoal(goal, e.currentTarget.checked);
              }}
            />
            <p class="muted">{goalHint(goal)}</p>
            {#if interrupted}
              <Alert tone="warning" title={m['journey.outage']()} />
              <Button size="sm" onclick={() => void prepare.resume(interrupted)}>
                {m['journey.recover']()}
              </Button>
            {/if}
            {#if prepare.capabilities}
              {#if goal === 'firmware'}
                <strong>{stateText(card.state, prepare.capabilities)}</strong>
                {#if car}<p class="muted">
                    {[car.train, car.mu_version].filter(Boolean).join(' · ')}
                  </p>{/if}
                {#if prepare.capabilities.route.length}<p>
                    {prepare.capabilities.route.at(-1)?.train}
                  </p>{/if}
                <details>
                  <summary>{m['availability.evidence']()}</summary>
                  <FirmwareDetails view={prepare.capabilities} {car} />
                </details>
              {:else}
                <PackageInfo view={prepare.capabilities} {card} {car} mapId={prepare.mapId} />
              {/if}
              {#if !enabled && car && card.state !== 'current'}
                <Button
                  variant="ghost"
                  size="sm"
                  onclick={() => void goto(resolve('/(app)/garage/[id]', { id: car.id }))}
                >
                  {m['availability.edit']()}
                </Button>
              {/if}
            {/if}
            {#if goal === 'maps' && prepare.goals.includes(goal) && prepare.capabilities && prepare.capabilities.maps.length > 1}
              <Select
                disabled={prepare.planning}
                label={m['prepare.map_region']()}
                value={prepare.mapId ?? ''}
                onchange={(id: string) => {
                  prepare.mapId = id;
                  prepare.recipe = null;
                }}
                options={prepare.capabilities.maps.map((pkg) => ({
                  value: pkg.id,
                  label:
                    (pkg.name ? localized(pkg.name, i18n.current) : pkg.id) +
                    (pkg.files[0]?.size ? ' · ' + formatBytes(pkg.files[0].size, i18n.current) : '')
                }))}
              />
              <p class="muted">{m['prepare.card_backup']()}</p>
            {/if}
          </li>
        {/each}
      </ul>
      {#if !prepare.expert}
        <p class="muted">{m['prepare.expert_off']()}</p>
      {/if}
      <div class="actions">
        <Button variant="ghost" icon={ArrowLeft} onclick={() => (prepare.step = 'unit')}>
          {m['prepare.back']()}
        </Button>
        <span class="spacer"></span>
        <Button
          variant="primary"
          icon={ArrowRight}
          loading={prepare.planning}
          disabled={!prepare.goalOptions?.length || prepare.goals.length === 0 || prepare.planning}
          onclick={() => void toRecipe()}
        >
          {m['prepare.show_recipe']()}
        </Button>
      </div>
    </section>
  {:else if prepare.step === 'recipe' && prepare.recipe}
    <section class="block" aria-labelledby="recipe-title">
      <h2 id="recipe-title">{m['prepare.recipe_title']()}</h2>
      <RecipePanel recipe={prepare.recipe} />
      {#if prepare.recipe.firmware_target && prepare.goals.length > 1}<Alert
          tone="info"
          title={m['journey.deferred']()}
        >
          {prepare.goals
            .filter((g) => g !== 'firmware')
            .map(goalLabel)
            .join(', ')}
        </Alert>{/if}
      {#if !job}
        <p class="muted">{m['prepare.recipe_nothing_yet']()}</p>
      {/if}
      <div class="actions">
        {#if !job}
          <Button variant="ghost" icon={ArrowLeft} onclick={() => (prepare.step = 'goals')}>
            {m['prepare.back']()}
          </Button>
          <span class="spacer"></span>
          <Button
            variant="primary"
            icon={Play}
            loading={prepare.starting}
            onclick={() => void prepare.start()}
          >
            {m['prepare.start']()}
          </Button>
        {/if}
      </div>
    </section>
  {:else if prepare.step === 'download' && job}
    <section class="block" aria-labelledby="download-title">
      <h2 id="download-title">{m['prepare.download_title']()}</h2>
      <DownloadStep />
      {#if !prepare.downloading && !browserImport.running}
        <Button variant="ghost" onclick={startOver}>{m['journey.pause']()}</Button>
      {/if}
    </section>
  {:else if prepare.step === 'drives' && job}
    <section class="block" aria-labelledby="drives-title">
      <h2 id="drives-title">{m['prepare.drives_title']()}</h2>
      {#if job.recipe.target_build}
        <p>{m['prepare.recipe_target_build']({ build: job.recipe.target_build })}</p>
      {/if}
      {#if manualLogos}
        {#key job.id}<LogoPicker
            jobId={job.id}
            initial={job.logo_files}
            onready={(ready: boolean) => {
              logosReady = ready;
            }}
          />{/key}
      {/if}
      {#if !manualLogos || logosReady}
        {#each job.recipe.drives as planned (planned.index)}
          <DriveCard {planned} />
        {/each}
      {/if}
      <div class="actions">
        <Button
          variant="ghost"
          icon={ArrowLeft}
          disabled={prepare.writing}
          onclick={() => void prepare.goTo('download')}
        >
          {m['prepare.back']()}
        </Button>
        {#if job.stage === 'steps' || job.stage === 'done'}
          <Button
            variant="primary"
            icon={ArrowRight}
            disabled={prepare.writing}
            onclick={() => (prepare.step = 'steps')}
          >
            {m['prepare.next']()}
          </Button>
        {/if}
      </div>
    </section>
  {:else if prepare.step === 'steps' && job}
    <div class="with-side" class:open={side !== null}>
      <section class="block" aria-labelledby="steps-title">
        <div class="heading">
          <h2 id="steps-title" data-print="hide">{m['steps.title']()}</h2>
          {#if ai.ready}
            <div data-print="hide">
              <Button
                size="sm"
                variant="ghost"
                icon={MessageSquare}
                onclick={() => void openChat(job.id)}
              >
                {m['assistant.ask_recipe']()}
              </Button>
            </div>
          {/if}
        </div>
        {#if prepare.steps.length > 0}
          {#key `${job.id}/${prepare.stepsLanguage ?? ''}`}
            <StepsView
              steps={prepare.steps}
              done={job.steps_done}
              title={m['steps.print_title']({ train: job.train_before })}
              ontoggle={(key: string, done: boolean) => void prepare.setStep(key, done)}
              onproblem={(step: StepView) => (side = { kind: 'problem', step })}
            />
          {/key}
        {/if}

        <div class="finish" data-print="hide">
          {#if job.outcome === null}
            <h3>{m['steps.finish_title']()}</h3>
            <div class="actions">
              {#if job.recipe.firmware_target || job.journey}
                {#if car}{#key job.id}<Installation name={car.name} />{/key}{/if}
              {:else}
                <Button
                  variant="primary"
                  icon={Flag}
                  onclick={() => void prepare.finish('success')}
                >
                  {m['steps.finish_success']()}
                </Button>
              {/if}
              <Button disabled={prepare.installing} onclick={() => void prepare.finish('failed')}>
                {m['steps.finish_failed']()}
              </Button>
              <Button
                disabled={prepare.installing}
                variant="ghost"
                onclick={() => void prepare.finish('cancelled')}
              >
                {m['steps.finish_cancelled']()}
              </Button>
            </div>
          {:else}
            <Alert
              tone={job.outcome === 'success' ? 'success' : 'info'}
              title={m['steps.finished']()}
            >
              <p>{m['steps.report_hint']()}</p>
            </Alert>
            <div class="actions">
              <Button variant="primary" icon={Send} onclick={() => (reporting = job.id)}>
                {m['history.report']()}
              </Button>
              {#if job.journey && job.outcome !== 'success'}
                <Button onclick={() => void prepare.resume(job.id, true)}>
                  {m['journey.retry']()}
                </Button>
              {:else if hasDeferred(job)}
                <Button
                  onclick={() => {
                    prepare.reviewDeferred(job);
                  }}
                >
                  {m['journey.review']()}
                </Button>
              {/if}
              <Button icon={RotateCcw} onclick={startOver}>{m['prepare.start_over']()}</Button>
            </div>
          {/if}
        </div>
      </section>
      {#if side}
        <aside
          data-print="hide"
          aria-label={side.kind === 'chat' ? m['assistant.ask_recipe']() : m['steps.problem']()}
        >
          <Card title={side.kind === 'chat' ? m['assistant.ask_recipe']() : m['steps.problem']()}>
            <div class="side">
              <div class="close">
                <Button size="sm" variant="ghost" icon={X} onclick={closeSide}>
                  {m['common.close']()}
                </Button>
              </div>
              {#if side.kind === 'chat'}
                {#if chat}
                  <ChatPanel {chat} placeholder={m['assistant.placeholder']()} />
                {/if}
              {:else}
                {#key side.step.key}
                  <ExplainPanel jobId={job.id} stepKey={side.step.key} stepTitle={side.step.text} />
                {/key}
              {/if}
            </div>
          </Card>
        </aside>
      {/if}
    </div>
  {/if}
</Page>

<ReportDialog jobId={reporting} onclose={() => (reporting = null)} />

<style>
  .with-side {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-6);
    align-items: start;
  }

  .with-side.open {
    grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
  }

  .heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .side {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .close {
    display: flex;
    justify-content: flex-end;
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  h2,
  h3,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  h3 {
    font-size: var(--font-size-base);
    line-height: var(--line-height-base);
    font-weight: var(--weight-semibold);
  }

  .choices,
  .goals {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(calc(var(--space-16) * 4), 1fr));
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .choice {
    display: flex;
    flex-direction: column;
    align-items: start;
    gap: var(--space-1);
    overflow-wrap: anywhere;
    width: 100%;
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
    background: var(--color-bg);
    color: var(--color-text);
    font: inherit;
    text-align: start;
    cursor: pointer;
  }

  .choice:hover {
    border-color: var(--color-border);
  }

  .choice[aria-pressed='true'] {
    border-color: var(--color-accent-border);
    background: var(--color-accent-subtle);
  }

  summary {
    cursor: pointer;
  }
  .goal {
    overflow-wrap: anywhere;
    font-size: var(--font-size-sm);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
  }

  .name {
    font-weight: var(--weight-medium);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .mono {
    font-family: var(--font-mono);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .spacer {
    flex: 1;
  }

  .finish {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding-top: var(--space-4);
    border-top: thin solid var(--color-border-subtle);
  }
</style>
