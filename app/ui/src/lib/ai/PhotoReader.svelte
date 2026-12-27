<script lang="ts">
  import { resolve } from '$app/paths';
  import Alert from '#lib/components/Alert.svelte';
  import Badge from '#lib/components/Badge.svelte';
  import Button from '#lib/components/Button.svelte';
  import Dialog from '#lib/components/Dialog.svelte';
  import { errorMessage } from '#lib/i18n.svelte.ts';
  import {
    commands,
    IpcError,
    unwrap,
    type PhotoField_Serialize as PhotoField,
    type PhotoResult_Serialize as PhotoResult
  } from '#lib/ipc/index.ts';
  import { m } from '#lib/paraglide/messages.js';
  import Camera from '@lucide/svelte/icons/camera';
  import Check from '@lucide/svelte/icons/check';
  import ScanText from '@lucide/svelte/icons/scan-text';
  import { onDestroy } from 'svelte';
  import { ai } from './ai.svelte.ts';
  import {
    FULL,
    cropFromPoints,
    plan,
    splitDataUrl,
    usableCrop,
    type Crop,
    type PhotoValues
  } from './image.ts';
  import { modelLabel } from './labels.ts';

  interface Props {
    onresult: (values: PhotoValues) => void;
  }

  let { onresult }: Props = $props();

  let open = $state(false);
  let url = $state<string | null>(null);
  let image = $state<HTMLImageElement | null>(null);
  let crop = $state<Crop>(FULL);
  let dragFrom: { x: number; y: number } | null = null;
  let sending = $state(false);
  let error = $state<IpcError | null>(null);
  let result = $state<PhotoResult | null>(null);
  // An answer for a photo that has since been closed or replaced is dropped.
  let request = 0;

  onDestroy(() => {
    if (url) URL.revokeObjectURL(url);
  });

  function show() {
    open = true;
    void ai.load();
  }

  function close() {
    open = false;
    request += 1;
    sending = false;
    if (url) URL.revokeObjectURL(url);
    url = null;
    result = null;
    error = null;
    crop = FULL;
  }

  function pick(event: Event) {
    const file = (event.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    request += 1;
    sending = false;
    if (url) URL.revokeObjectURL(url);
    url = URL.createObjectURL(file);
    crop = FULL;
    result = null;
    error = null;
  }

  function point(event: PointerEvent): { x: number; y: number } {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    return {
      x: (event.clientX - box.left) / box.width,
      y: (event.clientY - box.top) / box.height
    };
  }

  function down(event: PointerEvent) {
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    dragFrom = point(event);
    crop = { ...dragFrom, width: 0, height: 0 };
  }

  function move(event: PointerEvent) {
    if (!dragFrom) return;
    const at = point(event);
    crop = cropFromPoints(dragFrom.x, dragFrom.y, at.x, at.y);
  }

  function up() {
    dragFrom = null;
    crop = usableCrop(crop);
  }

  /** The cropped image as JPEG, long edge at most 1568 px. */
  function encode(img: HTMLImageElement): { mediaType: string; data: string } | null {
    const p = plan(img.naturalWidth, img.naturalHeight, crop);
    const canvas = document.createElement('canvas');
    canvas.width = p.width;
    canvas.height = p.height;
    const context = canvas.getContext('2d');
    if (!context) return null;
    context.drawImage(img, p.sx, p.sy, p.sw, p.sh, 0, 0, p.width, p.height);
    return splitDataUrl(canvas.toDataURL('image/jpeg', 0.9));
  }

  async function send() {
    if (!image) return;
    const encoded = encode(image);
    if (!encoded) return;
    const mine = ++request;
    sending = true;
    error = null;
    try {
      const read = unwrap(await commands.aiReadPhoto(encoded.mediaType, encoded.data));
      if (mine === request) result = read;
    } catch (e) {
      if (mine === request)
        error = e instanceof IpcError ? e : new IpcError({ code: 'unknown', params: {} });
    } finally {
      if (mine === request) sending = false;
    }
  }

  const fieldValue = (f: PhotoField | null | undefined) => (f ? (f.value ?? f.read) : undefined);

  function fill() {
    if (!result) return;
    onresult({
      train: fieldValue(result.train),
      muVersion: fieldValue(result.mu_version),
      hardwarePartNumber: fieldValue(result.hardware_part_numbers[0])
    });
    close();
  }

  const confidenceLabel = $derived(
    result?.confidence === 'high'
      ? m['photo.confidence_high']()
      : result?.confidence === 'medium'
        ? m['photo.confidence_medium']()
        : m['photo.confidence_low']()
  );
  const hasValues = $derived(
    result !== null &&
      (result.train !== null ||
        result.mu_version !== null ||
        result.hardware_part_numbers.length > 0)
  );
</script>

<Button variant="ghost" size="sm" icon={Camera} onclick={show}>{m['photo.open']()}</Button>

<Dialog {open} title={m['photo.title']()} description={m['photo.description']()} onclose={close}>
  <div class="body">
    {#if ai.status && !ai.ready}
      <p class="muted">
        {m['photo.no_key']()}
        <a href={resolve('/(app)/settings')}>{m['explain.open_settings']()}</a>
      </p>
    {:else}
      <label class="file">
        <span class="label">{m['photo.choose']()}</span>
        <input type="file" accept="image/jpeg,image/png,image/webp" onchange={pick} />
      </label>

      {#if url}
        <p class="muted">{m['photo.crop_hint']()}</p>
        <div
          class="frame"
          role="presentation"
          onpointerdown={down}
          onpointermove={move}
          onpointerup={up}
          onpointercancel={up}
        >
          <img bind:this={image} src={url} alt={m['photo.preview_alt']()} draggable="false" />
          <div
            class="crop"
            style:left="{crop.x * 100}%"
            style:top="{crop.y * 100}%"
            style:width="{crop.width * 100}%"
            style:height="{crop.height * 100}%"
          ></div>
        </div>
        <p class="muted">
          {m['photo.what_is_sent']({ model: modelLabel(ai.status?.model ?? '') })}
        </p>
      {/if}

      {#if error}
        <Alert tone="danger" title={errorMessage(error.code, error.params)} />
      {/if}

      {#if result}
        {#if result.refused}
          <Alert tone="info" title={m['photo.refused']()} />
        {:else}
          <dl>
            {#if result.train}
              <dt>{m['garage.train']()}</dt>
              <dd>
                <span class="mono">{result.train.read}</span>
                {#if result.train.error}
                  <span class="bad">
                    {errorMessage(result.train.error.code, result.train.error.params)}
                  </span>
                {/if}
              </dd>
            {/if}
            {#if result.mu_version}
              <dt>{m['garage.mu_version']()}</dt>
              <dd><span class="mono">{result.mu_version.read}</span></dd>
            {/if}
            {#each result.hardware_part_numbers as part, i (i)}
              <dt>{m['garage.hardware_part_number']()}</dt>
              <dd><span class="mono">{part.read}</span></dd>
            {/each}
            {#if result.software_part_number}
              <dt>{m['photo.software_part_number']()}</dt>
              <dd><span class="mono">{result.software_part_number}</span></dd>
            {/if}
          </dl>
          {#if result.confidence}
            <p>
              <Badge tone={result.confidence === 'high' ? 'success' : 'warning'}>
                {confidenceLabel}
              </Badge>
            </p>
          {/if}
          {#if !hasValues}
            <Alert tone="warning" title={m['photo.unreadable']()}>
              {result.unreadable_reason ?? ''}
            </Alert>
          {/if}
        {/if}
      {/if}
    {/if}
  </div>

  {#snippet actions()}
    <Button variant="ghost" onclick={close}>{m['common.cancel']()}</Button>
    {#if result && hasValues}
      <Button variant="primary" icon={Check} onclick={fill}>{m['photo.fill']()}</Button>
    {:else}
      <Button
        variant="primary"
        icon={ScanText}
        loading={sending}
        disabled={!url || !ai.ready || sending}
        onclick={() => void send()}
      >
        {m['photo.send']()}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .file {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .label {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
    font-weight: var(--weight-medium);
  }

  .frame {
    position: relative;
    align-self: center;
    max-width: 100%;
    touch-action: none;
    cursor: crosshair;
    user-select: none;
  }

  img {
    display: block;
    max-width: 100%;
    max-height: calc(var(--space-16) * 5);
  }

  .crop {
    position: absolute;
    border: var(--focus-ring-width) solid var(--color-accent-solid);
    pointer-events: none;
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-4);
    margin: 0;
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    display: flex;
    flex-direction: column;
    margin: 0;
  }

  .mono {
    font-family: var(--font-mono);
  }

  .bad {
    color: var(--color-danger-text);
    font-size: var(--font-size-sm);
    line-height: var(--line-height-sm);
  }

  p {
    margin: 0;
  }
</style>
