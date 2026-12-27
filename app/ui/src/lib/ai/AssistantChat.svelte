<script lang="ts">
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import IconButton from '#lib/components/IconButton.svelte';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import ArrowUp from '@lucide/svelte/icons/arrow-up';
  import Check from '@lucide/svelte/icons/check';
  import CircleSlash from '@lucide/svelte/icons/circle-slash';
  import ImagePlus from '@lucide/svelte/icons/image-plus';
  import LoaderCircle from '@lucide/svelte/icons/loader-circle';
  import Square from '@lucide/svelte/icons/square';
  import X from '@lucide/svelte/icons/x';
  import { onMount, tick } from 'svelte';
  import ActionCard from './ActionCard.svelte';
  import { ai } from './ai.svelte.ts';
  import AnswerText from './AnswerText.svelte';
  import { assistant } from './assistant.svelte.ts';
  import ConnectKey from './ConnectKey.svelte';
  import { encodePhoto, MAX_PHOTOS, type EncodedPhoto } from './image.ts';
  import { toolLabel } from './labels.ts';
  import WebSources from './WebSources.svelte';

  let photos = $state<EncodedPhoto[]>([]);
  let encoding = $state(false);
  let photoFailed = $state(false);
  let photoLimit = $state(false);
  let list = $state<HTMLElement | null>(null);
  let field = $state<HTMLTextAreaElement | null>(null);
  let picker = $state<HTMLInputElement | null>(null);

  onMount(() => {
    void ai.load();
    if (!garage.loaded) void garage.load();
  });

  const suggestions = $derived.by(() => {
    if (prepare.job && prepare.job.outcome === null) {
      return [m['agent.suggest_next'](), m['agent.suggest_problem'](), m['agent.suggest_drive']()];
    }
    const car = garage.cars.find((c) => c.id === prepare.carId) ?? garage.cars[0];
    if (!car) {
      return [
        m['agent.suggest_add_car'](),
        m['agent.suggest_find_version'](),
        m['agent.suggest_what_app']()
      ];
    }
    return [
      m['agent.suggest_what_new']({ car: car.name }),
      m['agent.suggest_maps']({ car: car.name }),
      m['agent.suggest_problem']()
    ];
  });

  // The newest words stay in view, unless the user scrolled up to read.
  let following = true;
  function onscroll() {
    if (list) following = list.scrollHeight - list.scrollTop - list.clientHeight < 80;
  }
  const activity = $derived.by(() => {
    const last = assistant.exchanges.at(-1);
    const part = last?.parts.at(-1);
    return [
      assistant.exchanges.length,
      last?.parts.length,
      part?.kind === 'text' ? part.text.length : part?.kind,
      last?.finish
    ].join();
  });
  $effect(() => {
    if (activity && following && list) list.scrollTop = list.scrollHeight;
  });

  // A question prepared elsewhere in the app lands in the field, ready to edit.
  $effect(() => {
    if (assistant.draft !== '') field?.focus();
  });

  async function send(text: string) {
    if (text.trim() === '' || assistant.busy || encoding) return;
    const attached = photos;
    assistant.draft = '';
    photos = [];
    photoFailed = false;
    photoLimit = false;
    following = true;
    await assistant.send(text, attached);
    await tick();
    field?.focus();
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const about = photos.length > 1 ? m['agent.photos_question'] : m['agent.photo_question'];
    void send(assistant.draft || (photos.length ? about() : ''));
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    (event.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
  }

  async function attach(files: readonly Blob[]) {
    if (files.length === 0 || encoding) return;
    photoFailed = false;
    photoLimit = false;
    encoding = true;
    // One after another: full-size photos of a phone take a lot of memory.
    for (const file of files) {
      if (photos.length >= MAX_PHOTOS) {
        photoLimit = true;
        break;
      }
      const photo = await encodePhoto(file).catch(() => null);
      if (photo) photos.push(photo);
      else photoFailed = true;
    }
    encoding = false;
  }

  function onpaste(event: ClipboardEvent) {
    const files = [...(event.clipboardData?.files ?? [])].filter((f) =>
      f.type.startsWith('image/')
    );
    if (files.length === 0) return;
    event.preventDefault();
    void attach(files);
  }
</script>

<div class="chat">
  <div class="scroll" bind:this={list} {onscroll}>
    {#if !ai.status}
      <div class="empty">
        {#if ai.error}
          <Alert tone="danger" title={errorMessage(ai.error.code, ai.error.params)}>
            {#snippet action()}
              <Button size="sm" loading={ai.busy} onclick={() => void ai.load()}>
                {m['availability.retry']()}
              </Button>
            {/snippet}
          </Alert>
        {:else}
          <p role="status">{m['ai.key_checking']()}</p>
        {/if}
      </div>
    {:else if !ai.ready}
      <ConnectKey />
    {:else if assistant.exchanges.length === 0}
      <div class="empty">
        <h2>{m['agent.hello']()}</h2>
        <p>{m['agent.hello_body']()}</p>
        <ul class="suggestions">
          {#each suggestions as text (text)}
            <li>
              <button type="button" onclick={() => void send(text)}>
                {text}
              </button>
            </li>
          {/each}
        </ul>
      </div>
    {:else}
      <ol class="turns" aria-live="polite" aria-busy={assistant.busy}>
        {#each assistant.exchanges as exchange, i (i)}
          <li>
            <div class="question">
              {#if exchange.photos.length}
                <div class="photos">
                  {#each exchange.photos as url, k (k)}
                    <img src={url} alt={m['agent.photo_alt']({ number: k + 1 })} />
                  {/each}
                </div>
              {/if}
              <p>{exchange.question}</p>
            </div>
            {#each exchange.parts as part, j (j)}
              {#if part.kind === 'text'}
                <AnswerText text={part.text} links={assistant.links} />
              {:else if part.kind === 'tool'}
                <p class={['tool', part.status]}>
                  {#if part.status === 'running'}
                    <LoaderCircle size={14} aria-hidden="true" />
                  {:else if part.status === 'done'}
                    <Check size={14} aria-hidden="true" />
                  {:else}
                    <CircleSlash size={14} aria-hidden="true" />
                  {/if}
                  {toolLabel(part.name)}
                </p>
              {:else}
                <ActionCard
                  action={part.action}
                  answer={part.answer}
                  onanswer={(approved: boolean) => void assistant.reply(part, approved)}
                />
              {/if}
            {/each}
            {#if exchange.sources.length && exchange.finish !== null}
              <WebSources sources={exchange.sources} />
            {/if}
            {#if exchange.error}
              <Alert tone="danger" title={errorMessage(exchange.error.code, exchange.error.params)}>
                {#snippet action()}
                  <Button
                    size="sm"
                    onclick={() => {
                      assistant.draft = exchange.question;
                    }}
                  >
                    {m['agent.ask_again']()}
                  </Button>
                {/snippet}
              </Alert>
            {:else if exchange.finish === 'refused'}
              <Alert tone="info" title={m['agent.refused_title']()}>
                {m['agent.refused_body']()}
                <a href={resolve('/(app)/guides')}>{m['agent.open_guides']()}</a>
              </Alert>
            {:else if exchange.finish === 'truncated'}
              <p class="muted">{m['agent.truncated']()}</p>
            {:else if exchange.finish === 'too_long'}
              <p class="muted">{m['agent.too_long']()}</p>
            {:else if exchange.finish === 'stopped'}
              <p class="muted">{m['agent.stopped']()}</p>
            {:else if exchange.finish === null && !assistant.asking && exchange.parts.at(-1)?.kind !== 'tool'}
              <p class="tool running">
                <LoaderCircle size={14} aria-hidden="true" />{m['agent.thinking']()}
              </p>
            {/if}
          </li>
        {/each}
      </ol>
    {/if}
  </div>

  {#if ai.ready}
    <form onsubmit={submit}>
      {#if photos.length}
        <ul class="attached">
          {#each photos as photo, i (photo)}
            <li>
              <img src={photo.url} alt={m['agent.photo_alt']({ number: i + 1 })} />
              <IconButton
                icon={X}
                size="sm"
                label={m['agent.photo_remove']({ number: i + 1 })}
                onclick={() => {
                  photos.splice(i, 1);
                  photoLimit = false;
                }}
              />
            </li>
          {/each}
        </ul>
        <p class="muted">{m['agent.photo_vin']()}</p>
      {/if}
      {#if photoFailed}
        <p class="failed" role="alert">{m['agent.photo_failed']()}</p>
      {/if}
      {#if photoLimit}
        <p class="failed" role="alert">{m['agent.photo_limit']({ count: MAX_PHOTOS })}</p>
      {/if}
      <div class="composer">
        <input
          bind:this={picker}
          class="visually-hidden"
          type="file"
          multiple
          tabindex="-1"
          aria-hidden="true"
          accept="image/jpeg,image/png,image/webp"
          onchange={(event) => {
            void attach([...(event.currentTarget.files ?? [])]);
            event.currentTarget.value = '';
          }}
        />
        <IconButton
          icon={ImagePlus}
          label={m['agent.photo_add']()}
          disabled={assistant.busy || encoding || photos.length >= MAX_PHOTOS}
          onclick={() => picker?.click()}
        />
        <textarea
          bind:this={field}
          bind:value={assistant.draft}
          rows="1"
          aria-label={m['agent.question']()}
          placeholder={m['agent.placeholder']()}
          {onkeydown}
          {onpaste}></textarea>
        {#if assistant.busy}
          <IconButton
            icon={Square}
            label={m['agent.stop']()}
            onclick={() => void assistant.stop()}
          />
        {:else}
          <button
            type="submit"
            class="send"
            aria-label={m['agent.send']()}
            disabled={encoding || (assistant.draft.trim() === '' && photos.length === 0)}
          >
            <ArrowUp size={16} strokeWidth={2} aria-hidden="true" />
          </button>
        {/if}
      </div>
    </form>
  {/if}
</div>

<style>
  .chat {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-height: 0;
    height: 100%;
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .empty {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: var(--space-3);
    min-height: 100%;
  }

  h2 {
    font-size: var(--font-size-lg);
    line-height: var(--line-height-lg);
    font-weight: var(--weight-semibold);
  }

  .empty p,
  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .suggestions {
    display: flex;
    flex-direction: column;
    align-items: start;
    gap: var(--space-2);
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
  }

  .suggestions button {
    padding: var(--space-2) var(--space-3);
    border: thin solid var(--color-border);
    border-radius: var(--radius-xl);
    background: var(--color-bg);
    text-align: start;
    cursor: pointer;
    transition: background-color var(--duration-fast) var(--ease-out);
  }

  .suggestions button:hover:not(:disabled) {
    background: var(--color-element-hover);
  }

  .turns {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    margin: 0;
    padding: 0 0 var(--space-2);
    list-style: none;
  }

  .turns > li {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .question {
    display: flex;
    flex-direction: column;
    align-self: end;
    align-items: end;
    gap: var(--space-2);
    max-width: 85%;
  }

  .question p {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-xl);
    background: var(--color-accent-subtle);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .question img {
    max-width: 100%;
    max-height: calc(var(--space-16) * 3);
    border-radius: var(--radius-lg);
  }

  .tool {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .running :global(svg) {
    animation: spin calc(var(--duration-normal) * 5) linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(1turn);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .running :global(svg) {
      animation: none;
    }
  }

  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .photos {
    display: flex;
    flex-wrap: wrap;
    justify-content: end;
    gap: var(--space-2);
  }

  /* Several photos share the width; one alone is shown larger. */
  .photos img:not(:only-child) {
    max-height: calc(var(--space-16) * 1.5);
  }

  .attached {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .attached li {
    display: flex;
    align-items: center;
  }

  .attached img {
    width: var(--space-12);
    height: var(--space-12);
    border-radius: var(--radius-md);
    object-fit: cover;
  }

  .failed {
    color: var(--color-danger-text);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .composer {
    display: flex;
    align-items: end;
    gap: var(--space-1);
    padding: var(--space-1);
    border: thin solid var(--color-border);
    border-radius: var(--radius-xl);
    background: var(--color-bg);
  }

  .composer:focus-within {
    border-color: var(--color-accent-border);
  }

  textarea {
    flex: 1;
    min-width: 0;
    max-height: calc(var(--space-16) * 2.5);
    padding: var(--space-2) var(--space-1);
    border: none;
    background: none;
    resize: none;
    field-sizing: content;
  }

  textarea:focus-visible {
    outline: none;
  }

  textarea::placeholder {
    color: var(--color-text-muted);
  }

  .send {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: calc(var(--space-8) + var(--space-1));
    height: calc(var(--space-8) + var(--space-1));
    padding: 0;
    border: none;
    border-radius: var(--radius-lg);
    background: var(--color-accent-solid);
    color: var(--color-on-accent);
    cursor: pointer;
  }

  .send:hover:not(:disabled) {
    background: var(--color-accent-solid-hover);
  }

  .send:disabled {
    background: var(--color-element);
    color: var(--color-text-muted);
    cursor: not-allowed;
  }
</style>
