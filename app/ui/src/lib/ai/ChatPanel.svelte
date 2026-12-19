<script lang="ts">
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import { openExternal } from '#lib/external.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import Send from '@lucide/svelte/icons/send';
  import Square from '@lucide/svelte/icons/square';
  import { parseAnswer } from './answer.ts';
  import type { Chat } from './chat.svelte.ts';
  import { modelLabel } from './labels.ts';

  interface Props {
    chat: Chat;
    /** Prefilled question, for example the error the user typed. */
    initial?: string;
    placeholder: string;
  }

  let { chat, initial = '', placeholder }: Props = $props();

  // svelte-ignore state_referenced_locally
  let question = $state(initial);
  const links = $derived(chat.session?.links ?? []);

  async function ask(event: SubmitEvent) {
    event.preventDefault();
    if (chat.asking || !question.trim()) return;
    const text = question;
    question = '';
    await chat.ask(text);
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || event.altKey || event.shiftKey || event.isComposing) return;
    if (event.key === 'Enter' && event.metaKey !== event.ctrlKey) {
      event.preventDefault();
      (event.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
    }
  }
</script>

<div class="chat">
  {#if chat.error}
    <Alert tone="danger" title={errorMessage(chat.error.code, chat.error.params)} />
  {/if}

  {#if chat.session}
    <details class="sent">
      <summary>{m['chat.what_is_sent']({ model: modelLabel(chat.session.model) })}</summary>
      <p class="muted">{m['chat.what_is_sent_body']()}</p>
      <pre>{chat.session.context}</pre>
    </details>

    <ol class="turns" aria-live="polite">
      {#each chat.turns as turn, i (i)}
        <li>
          <p class="question">{turn.question}</p>
          {#if turn.error}
            <Alert tone="danger" title={errorMessage(turn.error.code, turn.error.params)} />
          {:else if turn.finish === 'refused'}
            <Alert tone="info" title={m['chat.refused_title']()}>
              {m['chat.refused_body']()}
              <a href={resolve('/(app)/guides')}>{m['chat.open_guides']()}</a>
            </Alert>
          {:else}
            <div class="answer">
              {#each parseAnswer(turn.answer, links) as paragraph, j (j)}
                <p class:uncited={!paragraph.cited && turn.finish !== null}>
                  {#each paragraph.segments as segment, k (k)}
                    {#if segment.kind === 'link'}
                      <button
                        type="button"
                        class="link"
                        title={segment.url}
                        onclick={() => void openExternal(segment.url)}
                      >
                        {segment.text}<ExternalLink size={14} aria-hidden="true" />
                      </button>
                    {:else}
                      {segment.text}
                    {/if}
                  {/each}
                  {#if !paragraph.cited && turn.finish !== null}
                    <Badge tone="warning">{m['chat.no_source']()}</Badge>
                  {/if}
                </p>
              {/each}
              {#if turn.finish === null}
                <p class="muted">{m['chat.answering']()}</p>
              {/if}
            </div>
            {#if turn.finish === 'truncated'}
              <p class="muted">{m['chat.truncated']()}</p>
            {/if}
            {#if turn.usage}
              <p class="usage">
                {m['chat.usage']({
                  input: String(turn.usage.input_tokens + turn.usage.cache_read_tokens),
                  output: String(turn.usage.output_tokens)
                })}
              </p>
            {/if}
          {/if}
        </li>
      {/each}
    </ol>

    <form onsubmit={ask}>
      <label class="field">
        <span class="label">{m['chat.question']()}</span>
        <textarea rows="3" bind:value={question} {placeholder} {onkeydown}></textarea>
      </label>
      <p class="muted">{m['chat.vin_hint']()}</p>
      <div class="actions">
        {#if chat.asking}
          <Button variant="ghost" icon={Square} onclick={() => void chat.cancel()}>
            {m['chat.stop']()}
          </Button>
        {/if}
        <Button
          type="submit"
          variant="primary"
          icon={Send}
          disabled={chat.asking || question.trim() === ''}
        >
          {m['chat.ask']()}
        </Button>
      </div>
    </form>
  {/if}
</div>

<style>
  .chat,
  form,
  .turns > li,
  .answer {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .turns {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .question {
    align-self: flex-end;
    max-width: 85%;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--color-accent-subtle);
    color: var(--color-text);
    white-space: pre-wrap;
  }

  .answer p {
    margin: 0;
    line-height: var(--line-height-base);
    white-space: pre-wrap;
  }

  .answer p.uncited {
    color: var(--color-text-muted);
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
    cursor: pointer;
  }

  .muted,
  .usage {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .usage {
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
  }

  .sent summary {
    cursor: pointer;
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    color: var(--color-text-muted);
  }

  .sent pre {
    max-height: calc(var(--space-16) * 4);
    overflow: auto;
    margin: var(--space-2) 0 0;
    padding: var(--space-3);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-md);
    background: var(--color-bg-subtle);
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    line-height: var(--line-height-xs);
    white-space: pre-wrap;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .label {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  textarea {
    padding: var(--space-2) var(--space-3);
    border: thin solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-bg);
    color: var(--color-text);
    font: inherit;
    resize: vertical;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
