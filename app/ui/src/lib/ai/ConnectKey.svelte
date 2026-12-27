<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { openExternal } from '#lib/external.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import { ai } from './ai.svelte.ts';

  const KEYS_URL = 'https://platform.claude.com/settings/keys';

  let key = $state('');

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const value = key;
    // Cleared before the answer: the key must not stay in the page.
    key = '';
    await ai.saveKey(value);
  }
</script>

<div class="connect">
  <h2>{m['agent.connect_title']()}</h2>
  <p>{m['agent.connect_body']()}</p>
  <ol>
    <li>
      {m['agent.connect_step_key']()}
      <Button size="sm" icon={ExternalLink} onclick={() => void openExternal(KEYS_URL)}>
        {m['agent.connect_key_site']()}
      </Button>
    </li>
    <li>{m['agent.connect_step_credit']()}</li>
    <li>{m['agent.connect_step_paste']()}</li>
  </ol>
  <form onsubmit={save}>
    <TextField
      label={m['ai.key_label']()}
      hint={m['ai.key_hint']()}
      type="password"
      autocomplete="off"
      spellcheck={false}
      placeholder={m['agent.connect_key_example']()}
      bind:value={key}
    />
    <div>
      <Button
        type="submit"
        variant="primary"
        icon={KeyRound}
        loading={ai.busy}
        disabled={key.trim() === ''}
      >
        {m['agent.connect_save']()}
      </Button>
    </div>
  </form>
  {#if ai.error}
    <Alert tone="danger" title={errorMessage(ai.error.code, ai.error.params)} />
  {/if}
  {#if ai.status && !ai.status.keychain_available}
    <Alert tone="warning" title={m['ai.keychain_unavailable']()} />
  {/if}
  <p class="muted">{m['agent.connect_optional']()}</p>
</div>

<style>
  .connect,
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .connect {
    max-width: var(--reading-max-width);
  }

  form {
    max-width: calc(var(--sidebar-width) * 2);
  }

  h2 {
    font-size: var(--font-size-md);
    line-height: var(--line-height-md);
    font-weight: var(--weight-semibold);
  }

  ol {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding-left: var(--space-5);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }
</style>
