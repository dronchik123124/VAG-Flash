<script lang="ts">
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Select from '#lib/components/Select.svelte';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { commands, IpcError, unwrap, type RadioResult } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';

  let format = $state('mib2');
  let result = $state<RadioResult | null>(null);
  let error = $state('');
  let busy = $state(false);

  async function build() {
    result = null;
    error = '';
    busy = true;
    try {
      result = unwrap(
        await commands.buildRadioDatabase(
          format === 'mh2p',
          m['radio.base'](),
          m['radio.csv'](),
          m['radio.folder']()
        )
      );
    } catch (e) {
      if (e instanceof IpcError && e.code === 'cancelled') return;
      error = e instanceof IpcError ? errorMessage(e.code, e.params) : errorMessage('unknown', {});
    } finally {
      busy = false;
    }
  }
</script>

<details>
  <summary>{m['radio.open']()}</summary>
  <div class="builder">
    <p>{m['radio.help']()}</p>
    <Select
      label={m['radio.unit']()}
      options={[
        { label: m['radio.mib2'](), value: 'mib2' },
        { label: m['radio.mh2p'](), value: 'mh2p' }
      ]}
      bind:value={format}
      disabled={busy}
      onchange={() => {
        error = '';
        result = null;
      }}
    />
    <div><Button loading={busy} onclick={build}>{m['radio.start']()}</Button></div>
    {#if error}<Alert tone="danger" title={error} />{/if}
    {#if result}
      <Alert tone="success" title={m['radio.done']({ revision: result.revision })}>
        {m['radio.report']({
          stations: String(result.stations),
          logos: String(result.logos),
          skipped: String(result.skipped),
          conflicts: String(result.conflicts),
          missing: String(result.missing_pi)
        })}
      </Alert>
    {/if}
  </div>
</details>

<style>
  summary {
    cursor: pointer;
  }
  .builder {
    display: grid;
    gap: var(--space-3);
    margin-block-start: var(--space-3);
  }
</style>
