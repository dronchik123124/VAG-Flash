<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import Select from '#lib/components/Select.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import type { AiStatus, IpcError } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import PlugZap from '@lucide/svelte/icons/plug-zap';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import type { TestState } from './ai.svelte.ts';
  import { modelLabel } from './labels.ts';

  interface Props {
    status: AiStatus | null;
    /** The key could not be checked at all. */
    failed?: boolean;
    busy?: boolean;
    test: TestState;
    testError: IpcError | null;
    onsave: (key: string) => Promise<boolean>;
    onremove: () => void;
    ontest: () => void;
    onmodel: (model: string) => void;
  }

  let {
    status,
    failed = false,
    busy = false,
    test,
    testError,
    onsave,
    onremove,
    ontest,
    onmodel
  }: Props = $props();

  let key = $state('');
  let confirming = $state(false);

  const models = $derived(
    (status?.models ?? []).map((value) => ({ value, label: modelLabel(value) }))
  );

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const value = key;
    // Cleared before the answer: the key must not stay in the page.
    key = '';
    await onsave(value);
  }

  function remove() {
    confirming = false;
    onremove();
  }
</script>

<section aria-labelledby="ai">
  <h2 id="ai">{m['ai.title']()}</h2>
  <p class="muted">{m['ai.what_sent']()}</p>
  <p class="muted">{m['ai.cost_hint']()}</p>

  {#if status && !status.keychain_available}
    <Alert tone="warning" title={m['ai.keychain_unavailable']()} />
  {/if}

  <p class="state" aria-live="polite">
    {#if status}
      {status.has_key ? m['ai.key_saved']() : m['ai.key_missing']()}
    {:else if failed}
      {m['ai.key_unknown']()}
    {:else}
      {m['ai.key_checking']()}
    {/if}
  </p>

  <form class="key" onsubmit={save}>
    <TextField
      label={m['ai.key_label']()}
      hint={m['ai.key_hint']()}
      type="password"
      autocomplete="off"
      spellcheck={false}
      bind:value={key}
    />
    <div class="actions">
      <Button type="submit" icon={KeyRound} disabled={busy || key.trim() === ''}>
        {m['ai.save_key']()}
      </Button>
      {#if status?.has_key}
        <Button
          variant="ghost"
          icon={PlugZap}
          loading={test === 'testing'}
          disabled={busy}
          onclick={ontest}
        >
          {m['ai.test_key']()}
        </Button>
        <Button variant="danger" icon={Trash2} disabled={busy} onclick={() => (confirming = true)}>
          {m['ai.remove_key']()}
        </Button>
      {/if}
    </div>
  </form>

  {#if test === 'ok'}
    <Alert tone="success" title={m['ai.test_ok']()} />
  {:else if test === 'failed' && testError}
    <Alert tone="danger" title={errorMessage(testError.code, testError.params)} />
  {/if}

  {#if status}
    <div class="model">
      <Select
        label={m['ai.model']()}
        hint={m['ai.model_hint']()}
        options={models}
        value={status.model}
        disabled={busy}
        onchange={onmodel}
      />
    </div>
  {/if}
</section>

<Dialog
  open={confirming}
  title={m['ai.remove_title']()}
  description={m['ai.remove_description']()}
  onclose={() => (confirming = false)}
>
  {#snippet actions()}
    <Button variant="ghost" onclick={() => (confirming = false)}>{m['common.cancel']()}</Button>
    <Button variant="danger" icon={Trash2} onclick={remove}>{m['ai.remove_key']()}</Button>
  {/snippet}
</Dialog>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding-bottom: var(--space-6);
    border-bottom: thin solid var(--color-border-subtle);
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .state {
    margin: 0;
    font-weight: var(--weight-medium);
  }

  .key {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .model {
    max-width: var(--sidebar-width);
  }
</style>
