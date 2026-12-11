<script lang="ts">
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { openExternal } from '#lib/external.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import { commands, inTauri, IpcError, unwrap, type IssueMatch } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import MessageSquare from '@lucide/svelte/icons/message-square';
  import Search from '@lucide/svelte/icons/search';
  import { onDestroy } from 'svelte';
  import { ai } from './ai.svelte.ts';
  import { Chat } from './chat.svelte.ts';
  import ChatPanel from './ChatPanel.svelte';

  interface Props {
    jobId?: string | null;
    carId?: string | null;
    /** The step the problem happened on, `procedure/part/step`. */
    stepKey?: string | null;
    stepTitle?: string | null;
  }

  let { jobId = null, carId = null, stepKey = null, stepTitle = null }: Props = $props();

  let code = $state('');
  let looked = $state<string | null>(null);
  let matches = $state<IssueMatch[]>([]);
  let error = $state<IpcError | null>(null);
  let chat = $state<Chat | null>(null);

  onDestroy(() => void chat?.end());

  const text = (t: { en: string; uk: string }) => (i18n.current === 'uk' ? t.uk : t.en);

  async function lookup(event: SubmitEvent) {
    event.preventDefault();
    error = null;
    void chat?.end();
    chat = null;
    const value = code.trim();
    if (value === '' || !inTauri) {
      looked = value;
      matches = [];
      return;
    }
    try {
      matches = unwrap(await commands.explainLookup(value, jobId, carId));
      looked = value;
    } catch (e) {
      error = e instanceof IpcError ? e : new IpcError({ code: 'unknown', params: {} });
    }
  }

  async function askAssistant() {
    const value = code.trim();
    const next = new Chat(async () =>
      unwrap(
        await commands.explainStart(
          jobId,
          carId,
          stepKey,
          value === '' ? null : value,
          i18n.current
        )
      )
    );
    chat = next;
    await next.start();
  }
</script>

<div class="explain">
  {#if stepTitle}
    <p class="muted">{m['explain.step']({ step: stepTitle })}</p>
  {/if}

  <form class="lookup" onsubmit={lookup}>
    <TextField
      label={m['explain.code_label']()}
      hint={m['explain.code_hint']()}
      bind:value={code}
      mono
      autocomplete="off"
    />
    <div class="actions">
      <Button type="submit" icon={Search}>{m['explain.lookup']()}</Button>
    </div>
  </form>

  {#if error}
    <Alert tone="danger" title={errorMessage(error.code, error.params)} />
  {/if}

  {#if looked !== null}
    {#if matches.length > 0}
      <p class="muted">{m['explain.from_catalog']()}</p>
      {#each matches as issue (issue.id)}
        <Alert
          tone={issue.severity === 'danger'
            ? 'danger'
            : issue.severity === 'warning'
              ? 'warning'
              : 'info'}
          title={text(issue.symptom)}
        >
          <p><strong>{m['explain.cause']()}</strong> {text(issue.cause)}</p>
          <p><strong>{m['explain.fix']()}</strong> {text(issue.fix)}</p>
          <ul class="sources">
            {#each issue.sources as url (url)}
              <li>
                <button type="button" class="link" onclick={() => void openExternal(url)}>
                  {url}<ExternalLink size={14} aria-hidden="true" />
                </button>
              </li>
            {/each}
          </ul>
        </Alert>
      {/each}
    {:else}
      <p class="muted">{m['explain.no_match']()}</p>
    {/if}

    {#if !chat}
      {#if ai.ready}
        <div class="actions">
          <Button
            variant={matches.length > 0 ? 'ghost' : 'primary'}
            icon={MessageSquare}
            onclick={() => void askAssistant()}
          >
            {matches.length > 0 ? m['explain.ask_anyway']() : m['explain.ask']()}
          </Button>
        </div>
      {:else}
        <p class="muted">
          {m['explain.no_key']()}
          <a href={resolve('/(app)/settings')}>{m['explain.open_settings']()}</a>
        </p>
      {/if}
    {/if}
  {/if}

  {#if chat}
    <ChatPanel
      {chat}
      initial={code.trim() === '' ? '' : m['explain.question']({ code: code.trim() })}
      placeholder={m['explain.placeholder']()}
    />
  {/if}
</div>

<style>
  .explain,
  .lookup {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  p {
    margin: 0;
  }

  .sources {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .link {
    display: inline-flex;
    align-items: center;
    gap: var(--space-0-5);
    padding: 0;
    border: none;
    background: none;
    color: var(--color-accent-text);
    font: inherit;
    text-decoration: underline;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
</style>
