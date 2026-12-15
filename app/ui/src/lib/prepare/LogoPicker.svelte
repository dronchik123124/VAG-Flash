<script lang="ts">
  import { onMount } from 'svelte';
  import Alert from '#lib/components/Alert.svelte';
  import Checkbox from '#lib/components/Checkbox.svelte';
  import Button from '#lib/components/Button.svelte';
  import TextField from '#lib/components/TextField.svelte';
  import { commands, unwrap, IpcError, type StationPreview } from '#lib/ipc/index.ts';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import { m } from '#lib/paraglide/messages.js';
  import { prepare } from './prepare.svelte.ts';

  let {
    jobId,
    initial,
    onready
  }: { jobId?: string; initial?: string[] | null; onready?: (ready: boolean) => void } = $props();
  const storageKey = 'station-logos-v1';
  let stations = $state<StationPreview[]>([]);
  let selected = $state<string[]>([]);
  let search = $state('');
  let busy = $state(false);
  let saved = $state(false);
  let error = $state('');
  const filtered = $derived(
    stations.filter((s) =>
      s.station.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase())
    )
  );
  function fail(e: unknown) {
    error = e instanceof IpcError ? errorMessage(e.code, e.params) : errorMessage('unknown', {});
  }
  async function load() {
    busy = true;
    error = '';
    try {
      stations = unwrap(await commands.stationPreviews());
      let previous: unknown = initial;
      if (!previous) {
        try {
          previous = JSON.parse(localStorage.getItem(storageKey) ?? 'null');
        } catch {
          previous = null;
        }
      }
      selected = stations
        .filter((s) => Array.isArray(previous) && previous.includes(s.file))
        .map((s) => s.file);
      saved = !!initial && selected.length === initial.length && selected.length > 0;
      onready?.(saved);
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    if (jobId) {
      onready?.(false);
      void load();
    }
  });
  function change(files: string[]) {
    selected = files;
    saved = false;
    onready?.(false);
  }
  async function save() {
    busy = true;
    error = '';
    try {
      if (jobId) {
        const updated = unwrap(await commands.prepareSelectLogos(jobId, selected));
        if (prepare.job?.id !== jobId) return;
        prepare.job = updated;
      } else localStorage.setItem(storageKey, JSON.stringify(selected));
      saved = true;
      onready?.(true);
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="picker">
  {#if error}<Alert tone="danger" title={error} />{/if}
  {#if stations.length === 0}
    <div><Button loading={busy} onclick={load}>{m['logos.open']()}</Button></div>
  {:else}
    <TextField label={m['logos.search']()} type="search" bind:value={search} />
    <div class="actions">
      <Checkbox
        label={m['logos.all']()}
        disabled={busy}
        checked={selected.length === stations.length}
        onchange={() => {
          change(selected.length !== stations.length ? stations.map((s) => s.file) : []);
        }}
      />
      <span>
        {m['logos.count']({ count: String(selected.length), total: String(stations.length) })}
      </span>
      <Button disabled={saved || !selected.length} loading={busy} onclick={save}>
        {saved ? m['logos.saved']() : m['logos.save']()}
      </Button>
    </div>
    <div class="stations">
      {#each filtered as station (station.file)}
        <div class="station">
          <img alt="" loading="lazy" src={station.image} />
          <Checkbox
            label={station.station}
            disabled={busy}
            checked={selected.includes(station.file)}
            onchange={() => {
              change(
                !selected.includes(station.file)
                  ? [...selected, station.file]
                  : selected.filter((f) => f !== station.file)
              );
            }}
          />
        </div>
      {:else}
        <p>{m['logos.none']()}</p>
      {/each}
    </div>
  {/if}
</div>

<style>
  .picker,
  .stations {
    display: grid;
    gap: var(--space-3);
  }
  .actions,
  .station {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .actions {
    justify-content: space-between;
    flex-wrap: wrap;
  }
  .stations {
    grid-template-columns: repeat(auto-fit, minmax(calc(var(--space-6) * 10), 1fr));
    max-height: calc(var(--space-6) * 16);
    overflow: auto;
  }
  .station {
    padding: var(--space-2);
    border: thin solid var(--color-border);
    border-radius: var(--radius-sm);
  }
  img {
    width: calc(var(--space-6) * 3);
    object-fit: contain;
  }
</style>
