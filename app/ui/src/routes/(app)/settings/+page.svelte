<script lang="ts">
  import { updates } from '#lib/settings/updates.svelte.ts';
  import Button from '#lib/components/Button.svelte';
  import ProgressBar from '#lib/components/ProgressBar.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import { formatBytes, formatDateTime } from '#lib/drives/bytes.ts';
  import Page from '#lib/components/Page.svelte';
  import SegmentedControl from '#lib/components/SegmentedControl.svelte';
  import Select from '#lib/components/Select.svelte';
  import Switch from '#lib/components/Switch.svelte';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import {
    commands,
    inTauri,
    IpcError,
    unwrap,
    type CatalogInfo,
    type Locale,
    type Theme
  } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import AiSection from '#lib/ai/AiSection.svelte';
  import { ai } from '#lib/ai/ai.svelte.ts';
  import CacheSection from '#lib/settings/CacheSection.svelte';
  import { cache } from '#lib/settings/cache.svelte.ts';
  import { start } from '#lib/start/start.svelte.ts';
  import { theme } from '#lib/theme.svelte.ts';
  import { onMount, tick } from 'svelte';

  let error = $state<string>();
  let expert = $state(false);

  onMount(async () => {
    void cache.load();
    void ai.load();
    if (inTauri) expert = await commands.getExpertMode();
  });

  async function setExpert(enabled: boolean) {
    if (!inTauri) return;
    unwrap(await commands.setExpertMode(enabled));
  }

  async function save(action: () => Promise<void>) {
    error = undefined;
    try {
      await action();
    } catch (e) {
      error = e instanceof IpcError ? errorMessage(e.code, e.params) : m['error.unknown']();
    }
  }

  async function changeLanguage(value: Locale) {
    void save(() => i18n.set(value));
    // Changing locale remounts the layout, including the focused select.
    await tick();
    document
      .querySelector<HTMLSelectElement>('section[aria-labelledby="language"] select')
      ?.focus();
  }

  function catalogState(info: CatalogInfo): string {
    const time = info.checked_at ? formatDateTime(info.checked_at, i18n.current) : '';
    switch (info.check) {
      case 'pending':
        return m['catalog.pending']();
      case 'current':
        return m['catalog.current']({ time });
      case 'failed':
        return m['catalog.failed']({ time });
      case 'app_too_old':
        return m['catalog.app_too_old']();
      case 'off':
        return m['catalog.off']();
    }
  }

  const themes: { value: Theme; label: string }[] = [
    { value: 'system', label: m['settings.theme_system']() },
    { value: 'light', label: m['settings.theme_light']() },
    { value: 'dark', label: m['settings.theme_dark']() }
  ];

  const languages: { value: Locale; label: string }[] = [
    { value: 'en', label: m['settings.language_en']() },
    { value: 'uk', label: m['settings.language_uk']() }
  ];
</script>

<Page title={m['nav.settings']()} subtitle={m['settings.subtitle']()}>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  {#if ai.error}
    <p class="error" role="alert">{errorMessage(ai.error.code, ai.error.params)}</p>
  {/if}
  {#if cache.error}
    <p class="error" role="alert">{errorMessage(cache.error.code, cache.error.params)}</p>
  {/if}

  <section aria-labelledby="appearance">
    <h2 id="appearance">{m['settings.appearance']()}</h2>
    <div class="row">
      <span class="label">{m['settings.theme']()}</span>
      <SegmentedControl
        options={themes}
        value={theme.current}
        label={m['settings.theme']()}
        onchange={(value: Theme) => save(() => theme.set(value))}
      />
    </div>
    <Switch
      label={m['settings.show_start']()}
      checked={!start.hidden}
      onchange={(shown: boolean) => save(() => start.set(!shown))}
    />
  </section>

  <section aria-labelledby="language">
    <h2 id="language">{m['settings.language']()}</h2>
    <div class="select">
      <Select
        options={languages}
        value={i18n.current}
        label={m['settings.language']()}
        onchange={changeLanguage}
      />
    </div>
  </section>

  <section aria-labelledby="expert">
    <h2 id="expert">{m['settings.expert']()}</h2>
    <Switch
      label={m['settings.expert_mode']()}
      bind:checked={expert}
      onchange={(value: boolean) => save(() => setExpert(value))}
    />
    <p class="hint">{m['settings.expert_hint']()}</p>
  </section>

  <AiSection
    status={ai.status}
    failed={ai.error !== null}
    busy={ai.busy}
    test={ai.test}
    testError={ai.testError}
    onsave={(key: string) => ai.saveKey(key)}
    onremove={() => void ai.removeKey()}
    ontest={() => void ai.testKey()}
    onmodel={(model: string) => void ai.setModel(model)}
  />

  <section>
    <h2>{m['updates.title']()}</h2>
    <div class="row">
      <Button
        loading={updates.busy && !updates.version}
        disabled={updates.busy}
        onclick={() => void updates.check()}
      >
        {m['updates.check']()}
      </Button>
      {#if updates.version}
        <Button variant="primary" loading={updates.busy} onclick={() => void updates.install()}>
          {m['updates.install']({ version: updates.version })}
        </Button>
      {/if}
    </div>
    <div aria-live="polite">
      {#if updates.error}
        <p class="hint">{errorMessage(updates.error)}</p>
      {:else if updates.installing}
        <ProgressBar label={m['updates.title']()} />
        <p>{m['updates.installing']()}</p>
      {:else if updates.progress}
        <ProgressBar
          label={m['updates.downloading']()}
          value={updates.progress.total ? updates.progress.done : undefined}
          max={updates.progress.total ?? undefined}
        />
        <p class="hint">
          {updates.progress.total
            ? m['updates.downloaded_of']({
                done: formatBytes(updates.progress.done, i18n.current),
                total: formatBytes(updates.progress.total, i18n.current)
              })
            : formatBytes(updates.progress.done, i18n.current)}
        </p>
      {:else if updates.version}
        <p class="hint">{m['updates.hint']()}</p>
      {:else if updates.checked}
        <p>{m['updates.latest']()}</p>
      {/if}
    </div>
  </section>

  {#if catalog.info}
    <section>
      <h2>{m['catalog.title']()}</h2>
      <p class="hint">{m['catalog.hint']()}</p>
      <div class="row">
        <Button loading={catalog.checking} onclick={() => void catalog.check()}>
          {m['updates.check']()}
        </Button>
      </div>
      <div aria-live="polite">
        <p>{m['catalog.version']({ version: catalog.info.version })}</p>
        <p class="hint">{catalogState(catalog.info)}</p>
      </div>
    </section>
  {/if}

  <CacheSection
    info={cache.info}
    busy={cache.busy}
    onchoose={() => cache.chooseFolder()}
    ondefault={() => cache.useDefaultFolder()}
    onclear={() => cache.clear()}
  />
</Page>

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

  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
  }

  .label {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  .hint {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .select {
    max-width: var(--sidebar-width);
  }

  .error {
    padding: var(--space-3) var(--space-4);
    border: thin solid var(--color-danger-border);
    border-radius: var(--radius-md);
    background: var(--color-danger-subtle);
    color: var(--color-danger-text);
  }
</style>
