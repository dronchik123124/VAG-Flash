<script lang="ts">
  import { goalLabel } from '#lib/prepare/labels.ts';
  const components = ['station_database', 'logos', 'poi', 'toolbox', 'gracenote'] as const;
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Button from '#lib/components/Button.svelte';
  import Card from '#lib/components/Card.svelte';
  import Page from '#lib/components/Page.svelte';
  import Select from '#lib/components/Select.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { catalog } from '#lib/catalog.svelte.ts';
  import type { PhotoValues } from '#lib/ai/image.ts';
  import PhotoReader from '#lib/ai/PhotoReader.svelte';
  import FindTrainPanel from '#lib/garage/FindTrainPanel.svelte';
  import TrainDetails from '#lib/garage/TrainDetails.svelte';
  import JobHistory from '#lib/prepare/JobHistory.svelte';
  import { prepare } from '#lib/prepare/prepare.svelte.ts';
  import {
    BRANDS,
    MAX_YEAR,
    MIN_YEAR,
    canSave,
    checksPassed,
    emptyForm,
    fromCar,
    localErrors,
    toInput,
    type CarForm,
    type RemoteChecks
  } from '#lib/garage/carForm.ts';
  import { garage } from '#lib/garage/garage.svelte.ts';
  import { brandLabel, familyName } from '#lib/garage/labels.ts';
  import { errorMessage, i18n } from '#lib/i18n.svelte.ts';
  import {
    commands,
    inTauri,
    IpcError,
    type CommandError,
    type DecodedTrain_Serialize as DecodedTrain
  } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import CircleHelp from '@lucide/svelte/icons/circle-help';
  import Save from '@lucide/svelte/icons/save';
  import { onMount } from 'svelte';

  /** Missing when adding a new car. */
  let { id }: { id?: string } = $props();

  let form = $state<CarForm>(emptyForm());
  let brandPinned = $state(false);
  let loadError = $state<string | null>(null);
  let saveError = $state<string | null>(null);
  let saving = $state(false);
  let touched = $state({ name: false, year: false });
  let showHelp = $state(false);
  /** Closed for a new car: the first visit should ask for as little as possible. */
  let moreOpen = $state(false);
  /** Fields filled from a photo; the user checks them before saving. */
  let fromPhoto = $state({ train: false, muVersion: false, hardwarePartNumber: false });

  function applyPhoto(values: PhotoValues) {
    if (values.train) form.train = values.train;
    if (values.muVersion) form.muVersion = values.muVersion;
    if (values.hardwarePartNumber) {
      form.hardwarePartNumber = values.hardwarePartNumber;
      moreOpen = true;
    }
    fromPhoto = {
      train: values.train !== undefined,
      muVersion: values.muVersion !== undefined,
      hardwarePartNumber: values.hardwarePartNumber !== undefined
    };
  }

  let decoded = $state<DecodedTrain | null>(null);
  let observedMu = $state<string | null>(null);
  let trainError = $state<CommandError | null>(null);
  let checks = $state<RemoteChecks>({
    train: 'empty',
    muVersion: 'empty',
    hardwarePartNumber: 'empty'
  });
  let muError = $state<string | null>(null);
  let partError = $state<string | null>(null);

  onMount(async () => {
    if (id === undefined || !inTauri) return;
    try {
      form = fromCar(await garage.get(id));
      brandPinned = form.brand !== '';
      moreOpen = form.hardwarePartNumber !== '' || form.hardwareVersion !== '';
    } catch (error) {
      loadError =
        error instanceof IpcError ? errorMessage(error.code, error.params) : m['error.unknown']();
    }
  });

  // Each check ignores answers to an older value, so fast typing never shows a stale result.
  $effect(() => {
    const value = form.train;
    const version = catalog.info?.version;
    if (value.trim() === '') {
      checks.train = 'empty';
      decoded = null;
      trainError = null;
      return;
    }
    if (!inTauri) return;
    let current = true;
    checks.train = 'pending';
    void commands.decodeTrain(value).then((result) => {
      if (!current || version !== catalog.info?.version) return;
      if (result.status === 'ok') {
        decoded = result.data;
        trainError = null;
        checks.train = result.data.catalog_build?.archive_preview ? 'invalid' : 'valid';
      } else {
        decoded = null;
        trainError = result.error;
        checks.train = 'invalid';
      }
    });
    return () => {
      current = false;
    };
  });

  $effect(() => {
    if (!brandPinned && !decoded?.catalog_build?.archive_preview)
      form.brand = decoded?.suggested_brand ?? '';
  });

  $effect(() => {
    const value = form.muVersion;
    observedMu = null;
    if (value.trim() === '') {
      checks.muVersion = 'empty';
      muError = null;
      return;
    }
    if (!inTauri) return;
    let current = true;
    checks.muVersion = 'pending';
    void commands.checkMuVersion(value).then((result) => {
      if (!current) return;
      checks.muVersion = result.status === 'ok' ? 'valid' : 'invalid';
      if (result.status === 'ok') observedMu = result.data;
      muError = result.status === 'ok' ? null : errorMessage(result.error.code);
    });
    return () => {
      current = false;
    };
  });

  $effect(() => {
    const value = form.hardwarePartNumber;
    if (value.trim() === '') {
      checks.hardwarePartNumber = 'empty';
      partError = null;
      return;
    }
    if (!inTauri) return;
    let current = true;
    checks.hardwarePartNumber = 'pending';
    void commands.checkHardwarePartNumber(value).then((result) => {
      if (!current) return;
      checks.hardwarePartNumber = result.status === 'ok' ? 'valid' : 'invalid';
      partError = result.status === 'ok' ? null : errorMessage(result.error.code);
    });
    return () => {
      current = false;
    };
  });

  const errors = $derived(localErrors(form));
  const family = $derived(decoded ? catalog.family(decoded.family) : undefined);
  const unsupported = $derived(decoded !== null && family?.supported !== true);
  const states = $derived([
    { value: '', label: m['garage.unknown']() },
    { value: 'true', label: m['garage.yes']() },
    { value: 'false', label: m['garage.no']() }
  ]);
  const brandOptions = $derived([
    { value: '' as const, label: m['garage.brand_none']() },
    ...BRANDS.map((brand) => ({ value: brand, label: brandLabel(brand) }))
  ]);

  function fieldError(field: 'name' | 'year'): string | undefined {
    // A complete four-digit year can be judged while it is typed.
    const shown = touched[field] || (field === 'year' && form.year.trim().length >= 4);
    if (!shown || !errors[field]) return undefined;
    return field === 'name'
      ? m['garage.name_required']()
      : m['garage.year_invalid']({ min: String(MIN_YEAR), max: String(MAX_YEAR) });
  }

  async function onsubmit(event: SubmitEvent) {
    event.preventDefault();
    touched = { name: true, year: true };
    if (!canSave(form, checks) || saving) return;
    saving = true;
    saveError = null;
    try {
      const input = toInput(form);
      if (id === undefined) {
        const car = await garage.create(input);
        // A running download or write keeps its job on screen.
        if (!prepare.busy) {
          prepare.forCar(car.id);
          await goto(resolve('/(app)/prepare'));
          return;
        }
      } else {
        await garage.update(id, input);
      }
      await goto(resolve('/(app)/garage'));
    } catch (error) {
      saveError =
        error instanceof IpcError ? errorMessage(error.code, error.params) : m['error.unknown']();
    } finally {
      saving = false;
    }
  }
</script>

<Page
  title={id === undefined ? m['garage.add_title']() : m['garage.edit_title']()}
  subtitle={m['garage.form_subtitle']()}
>
  <div class="layout">
    <div class="main">
      <form {onsubmit} novalidate>
        {#if loadError}
          <Alert tone="danger" title={loadError} />
        {/if}

        <Card title={m['garage.unit_title']()}>
          <div class="fields">
            {#if fromPhoto.train || fromPhoto.muVersion || fromPhoto.hardwarePartNumber}
              <Alert tone="warning" title={m['photo.filled_title']()}>
                {m['photo.filled_body']()}
              </Alert>
            {/if}
            <div class="train">
              <TextField
                label={m['garage.train']()}
                hint={fromPhoto.train ? m['photo.filled_hint']() : m['garage.train_hint']()}
                bind:value={form.train}
                error={trainError ? errorMessage(trainError.code, trainError.params) : undefined}
                mono
                required
                autocomplete="off"
              />
              <div class="train-actions">
                <Button
                  variant="ghost"
                  size="sm"
                  icon={CircleHelp}
                  aria-expanded={showHelp}
                  aria-controls="find-train"
                  onclick={() => (showHelp = !showHelp)}
                >
                  {m['garage.where_title']()}
                </Button>
                <PhotoReader onresult={applyPhoto} />
              </div>
            </div>

            <div aria-live="polite">
              {#if decoded}
                <TrainDetails train={decoded} {observedMu} />
              {/if}
            </div>

            {#if decoded && unsupported}
              <Alert tone="info" title={m['garage.unsupported_title']()}>
                {m['garage.unsupported_body']({
                  family: familyName(family, decoded.family, i18n.current)
                })}
              </Alert>
            {/if}

            <div class="row">
              <TextField
                label={m['garage.mu_version']()}
                hint={fromPhoto.muVersion
                  ? m['photo.filled_hint']()
                  : m['garage.mu_version_hint']()}
                bind:value={form.muVersion}
                error={muError ?? undefined}
                mono
                autocomplete="off"
              />
              <TextField
                label={m['garage.map_version']()}
                hint={m['garage.map_version_hint']()}
                value={form.versions['maps'] ?? ''}
                oninput={(event: Event & { currentTarget: HTMLInputElement }) =>
                  (form.versions['maps'] = event.currentTarget.value)}
                mono
                autocomplete="off"
              />
            </div>
            <Select
              label={m['garage.navigation']()}
              options={states}
              bind:value={form.navigation}
            />
          </div>
        </Card>

        <Card title={m['garage.car_title']()}>
          <div class="fields">
            <TextField
              label={m['garage.name']()}
              hint={m['garage.name_hint']()}
              bind:value={form.name}
              error={fieldError('name')}
              required
              autocomplete="off"
              onblur={() => (touched.name = true)}
            />
            <div class="row">
              <Select
                label={m['garage.brand']()}
                options={brandOptions}
                bind:value={form.brand}
                onchange={() => (brandPinned = true)}
              />
              <TextField label={m['garage.model']()} bind:value={form.model} autocomplete="off" />
              <TextField
                label={m['garage.year']()}
                bind:value={form.year}
                inputmode="numeric"
                autocomplete="off"
                error={fieldError('year')}
                onblur={() => (touched.year = true)}
              />
            </div>
          </div>
        </Card>

        <details class="more" open={moreOpen}>
          <summary>{m['garage.more_details']()}</summary>
          <div class="fields">
            <div class="row">
              <TextField
                label={m['garage.hardware_part_number']()}
                hint={fromPhoto.hardwarePartNumber
                  ? m['photo.filled_hint']()
                  : m['garage.hardware_part_number_hint']()}
                bind:value={form.hardwarePartNumber}
                error={partError ?? undefined}
                mono
                autocomplete="off"
              />
              <TextField
                label={m['garage.hardware_version']()}
                bind:value={form.hardwareVersion}
                autocomplete="off"
              />
            </div>
            <Select label={m['garage.nav_button']()} options={states} bind:value={form.navButton} />
            <p class="hint">{m['availability.versions']()}</p>
            <div class="row">
              {#each components as goal (goal)}
                <TextField
                  label={goalLabel(goal)}
                  value={form.versions[goal] ?? ''}
                  oninput={(event: Event & { currentTarget: HTMLInputElement }) =>
                    (form.versions[goal] = event.currentTarget.value)}
                  autocomplete="off"
                />
              {/each}
            </div>
            <TextField label={m['garage.notes']()} bind:value={form.notes} autocomplete="off" />
          </div>
        </details>

        {#if saveError}
          <Alert tone="danger" title={saveError} />
        {/if}

        <div class="actions">
          <Button
            variant="ghost"
            icon={ArrowLeft}
            onclick={() => void goto(resolve('/(app)/garage'))}
          >
            {m['common.cancel']()}
          </Button>
          <Button
            type="submit"
            variant="primary"
            icon={Save}
            loading={saving}
            disabled={!checksPassed(checks)}
          >
            {id === undefined ? m['garage.save_next']() : m['garage.save']()}
          </Button>
        </div>
      </form>
      {#if id !== undefined}
        <Card>
          <JobHistory carId={id} />
        </Card>
      {/if}
    </div>

    {#if showHelp}
      <aside id="find-train" aria-label={m['garage.where_title']()}>
        <Card title={m['garage.where_title']()}>
          <FindTrainPanel brand={form.brand === '' ? null : form.brand} />
        </Card>
      </aside>
    {/if}
  </div>
</Page>

<style>
  .layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-6);
    align-items: start;
  }

  .layout:has(aside) {
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
  }

  .main,
  form,
  .fields {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(calc(var(--space-16) * 3), 1fr));
    gap: var(--space-4);
  }

  .train {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
  }

  .train > :global(:first-child) {
    align-self: stretch;
  }

  .train-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .more {
    padding: var(--space-4);
    border: thin solid var(--color-border-subtle);
    border-radius: var(--radius-lg);
  }

  .more .fields {
    margin-top: var(--space-4);
  }

  summary {
    cursor: pointer;
    font-weight: var(--weight-medium);
  }

  .hint {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
