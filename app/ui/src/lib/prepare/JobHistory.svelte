<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import IconButton from '#lib/components/IconButton.svelte';
  import { formatDateTime } from '#lib/drives/bytes.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import type { IpcError } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ArrowRight from '@lucide/svelte/icons/arrow-right';
  import Send from '@lucide/svelte/icons/send';
  import Trash from '@lucide/svelte/icons/trash';
  import { goalLabel, outcomeLabel, stageLabel } from './labels.ts';
  import { hasDeferred } from './wizard.ts';
  import { asIpcError, deleteJob, listJobs, prepare, type JobView } from './prepare.svelte.ts';
  import ReportDialog from './ReportDialog.svelte';

  let { carId }: { carId: string } = $props();

  let jobs = $state<JobView[]>([]);
  let error = $state<IpcError | null>(null);
  let reporting = $state<string | null>(null);
  let deleting = $state<JobView | null>(null);

  async function load() {
    try {
      jobs = await listJobs(carId);
      error = null;
    } catch (e) {
      error = asIpcError(e);
    }
  }

  $effect(() => {
    void load();
  });

  async function open(jobId: string, retry = false) {
    await prepare.resume(jobId, retry);
    await goto(resolve('/(app)/prepare'));
  }

  async function review(job: JobView) {
    prepare.reviewDeferred(job);
    await goto(resolve('/(app)/prepare'));
  }

  async function remove() {
    const job = deleting;
    deleting = null;
    if (!job) return;
    try {
      await deleteJob(job.id);
      // Prepare must not keep showing a job that no longer exists.
      if (prepare.job?.id === job.id) prepare.reset();
      await load();
    } catch (e) {
      error = asIpcError(e);
    }
  }

  function tone(job: JobView): 'success' | 'danger' | 'neutral' | 'accent' {
    if (job.outcome === 'success') return 'success';
    if (job.outcome === 'failed') return 'danger';
    if (job.outcome === 'cancelled') return 'neutral';
    return 'accent';
  }
</script>

<section aria-labelledby="history-title">
  <h2 id="history-title">{m['history.title']()}</h2>
  {#if error}
    <Alert tone="danger" title={errorMessage(error.code, error.params)} />
  {/if}
  {#if jobs.length === 0}
    <p class="muted">{m['history.empty']()}</p>
  {:else}
    <ul>
      {#each jobs as job (job.id)}
        <li>
          <div class="main">
            <span class="goals">{job.goals.map(goalLabel).join(', ')}</span>
            <span class="muted">
              {formatDateTime(job.created, i18n.current)} ·
              <span class="mono">{job.train_before}</span>
              {#if job.journey}
                {@const j = job.journey}
                <span class="mono">
                  → {j.route[j.completed.length]?.train} · {j.completed.length + 1}/{j.route.length}
                  {j.confirmed ? m['journey.confirmed']() : ''}
                </span>
                {#each j.attempts as attempt, i (i)}<span>
                    {formatDateTime(attempt[0], i18n.current)} · {outcomeLabel(attempt[1])}
                  </span>{/each}
              {/if}
            </span>
          </div>
          <Badge tone={tone(job)}>
            {job.outcome ? outcomeLabel(job.outcome) : stageLabel(job.stage)}
          </Badge>
          <div class="actions">
            {#if job.outcome === null}
              <Button size="sm" icon={ArrowRight} onclick={() => void open(job.id)}>
                {m['history.continue']()}
              </Button>
            {:else}
              {#if job.journey && job.outcome !== 'success'}
                <Button size="sm" onclick={() => void open(job.id, true)}>
                  {m['journey.retry']()}
                </Button>
              {:else if hasDeferred(job)}
                <Button size="sm" onclick={() => void review(job)}>
                  {m['journey.review']()}
                </Button>
              {/if}
              <Button size="sm" icon={Send} onclick={() => (reporting = job.id)}>
                {m['history.report']()}
              </Button>
            {/if}
            <IconButton
              size="sm"
              icon={Trash}
              label={m['history.delete']()}
              onclick={() => (deleting = job)}
            />
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<ReportDialog jobId={reporting} onclose={() => (reporting = null)} />

<Dialog
  open={deleting !== null}
  title={m['history.delete_title']()}
  description={m['history.delete_body']()}
  onclose={() => (deleting = null)}
>
  {#snippet actions()}
    <Button variant="ghost" onclick={() => (deleting = null)}>{m['common.cancel']()}</Button>
    <Button variant="danger" icon={Trash} onclick={() => void remove()}>
      {m['history.delete']()}
    </Button>
  {/snippet}
</Dialog>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
  }

  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .goals {
    font-weight: var(--weight-medium);
  }

  .actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .mono {
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
  }
</style>
