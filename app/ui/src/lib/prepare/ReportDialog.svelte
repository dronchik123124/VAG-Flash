<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import { openExternal } from '#lib/external.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import type { IpcError, ReportView } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Send from '@lucide/svelte/icons/send';
  import { asIpcError, loadReport } from './prepare.svelte.ts';

  interface Props {
    /** The job to report; null keeps the dialog closed. */
    jobId: string | null;
    onclose: () => void;
  }

  let { jobId, onclose }: Props = $props();

  let report = $state<ReportView | null>(null);
  let error = $state<IpcError | null>(null);

  $effect(() => {
    const id = jobId;
    report = null;
    error = null;
    if (id === null) return;
    let current = true;
    loadReport(id).then(
      (r) => {
        if (current) report = r;
      },
      (e: unknown) => {
        if (current) error = asIpcError(e);
      }
    );
    return () => {
      current = false;
    };
  });

  async function send() {
    if (!report) return;
    await openExternal(report.url);
    onclose();
  }
</script>

<Dialog
  open={jobId !== null}
  title={m['history.report_title']()}
  description={m['history.report_description']()}
  {onclose}
>
  {#if error}
    <Alert tone="danger" title={errorMessage(error.code, error.params)} />
  {:else if report}
    <p class="title">{report.title}</p>
    <pre>{report.body}</pre>
    <p class="muted">{m['history.report_privacy']()}</p>
  {/if}
  {#snippet actions()}
    <Button variant="ghost" onclick={onclose}>{m['common.cancel']()}</Button>
    <Button variant="primary" icon={Send} disabled={!report} onclick={() => void send()}>
      {m['history.report_open']()}
    </Button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
  }

  .title {
    font-weight: var(--weight-semibold);
  }

  pre {
    margin: 0;
    padding: var(--space-3) var(--space-4);
    max-height: calc(var(--space-16) * 4);
    overflow: auto;
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    white-space: pre-wrap;
    word-break: break-all;
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
