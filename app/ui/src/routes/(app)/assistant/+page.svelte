<script lang="ts">
  import { resolve } from '$app/paths';
  import { ai } from '#lib/ai/ai.svelte.ts';
  import { Chat } from '#lib/ai/chat.svelte.ts';
  import ChatPanel from '#lib/ai/ChatPanel.svelte';
  import ExplainPanel from '#lib/ai/ExplainPanel.svelte';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Card from '#lib/components/Card.svelte';
  import Page from '#lib/components/Page.svelte';
  import Select from '#lib/components/Select.svelte';
  import { formatDateTime } from '#lib/drives/bytes.ts';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { i18n } from '#lib/i18n.svelte.ts';
  import { commands, inTauri, unwrap, type JobView } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { goalLabel } from '#lib/prepare/labels.ts';
  import MessageSquarePlus from '@lucide/svelte/icons/message-square-plus';
  import { onDestroy, onMount } from 'svelte';

  let jobs = $state<JobView[]>([]);
  let jobId = $state('');
  let chat = $state<Chat | null>(null);

  onMount(async () => {
    void garage.load();
    await ai.load();
    if (inTauri) {
      try {
        jobs = unwrap(await commands.prepareList(null));
      } catch {
        jobs = [];
      }
    }
  });

  onDestroy(() => void chat?.end());

  const options = $derived([
    { value: '', label: m['assistant.no_job']() },
    ...jobs.map((job) => ({
      value: job.id,
      label: m['assistant.job_label']({
        car: garage.cars.find((c) => c.id === job.car_id)?.name ?? job.train_before,
        goals: job.goals.map(goalLabel).join(', '),
        date: formatDateTime(job.created, i18n.current)
      })
    }))
  ]);
  const selectedJob = $derived(jobId === '' ? null : jobId);

  async function startChat() {
    void chat?.end();
    const job = selectedJob;
    const next = new Chat(async () =>
      unwrap(await commands.assistantStart(job, null, i18n.current))
    );
    chat = next;
    await next.start();
  }

  function changeJob(value: string) {
    jobId = value;
    void chat?.end();
    chat = null;
  }
</script>

<Page title={m['nav.assistant']()} subtitle={m['assistant.subtitle']()}>
  {#if ai.status && !ai.ready}
    <Alert tone="info" title={m['assistant.no_key_title']()}>
      {m['assistant.no_key_body']()}
      <a href={resolve('/(app)/settings')}>{m['explain.open_settings']()}</a>
    </Alert>
  {/if}

  <div class="job">
    <Select
      label={m['assistant.job']()}
      hint={m['assistant.job_hint']()}
      {options}
      value={jobId}
      onchange={changeJob}
    />
  </div>

  <Card title={m['assistant.ask_title']()}>
    <div class="block">
      <p class="muted">{m['assistant.ask_body']()}</p>
      {#if chat}
        <ChatPanel {chat} placeholder={m['assistant.placeholder']()} />
      {/if}
      <div class="actions">
        <Button
          variant={chat ? 'ghost' : 'primary'}
          icon={MessageSquarePlus}
          disabled={!ai.ready || chat?.starting === true}
          onclick={() => void startChat()}
        >
          {chat ? m['assistant.new_conversation']() : m['assistant.start']()}
        </Button>
      </div>
    </div>
  </Card>

  <Card title={m['explain.title']()}>
    {#key selectedJob}
      <ExplainPanel jobId={selectedJob} />
    {/key}
  </Card>
</Page>

<style>
  .job {
    max-width: calc(var(--sidebar-width) * 2);
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
