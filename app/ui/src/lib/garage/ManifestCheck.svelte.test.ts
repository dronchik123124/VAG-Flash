import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { commands } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import ManifestCheck from './ManifestCheck.svelte';

afterEach(() => {
  vi.restoreAllMocks();
});

it('compares local bytes with the saved car and clears stale results on variant edits', async () => {
  const inspect = vi.spyOn(commands, 'inspectMst2').mockResolvedValue({
    status: 'ok',
    data: {
      firmware: {
        release: 'MST2_EU_VW_PQ_P0255T',
        mu: 'MU0255',
        vendor: 'TechniSat',
        regions: ['Europe', 'RoW'],
        variants: ['17214', '17215', '17216', '17217'],
        supported_trains: [],
        sha256: 'a'.repeat(64),
        observed: true,
        conflict: null,
        transition: null,
        listed: true
      }
    }
  });
  const { container } = render(ManifestCheck, { carId: 'garage-id' });
  const variant = screen.getByLabelText(m['manifest.variant']());
  await fireEvent.input(variant, { target: { value: '17216' } });
  const picker = container.querySelector('input[type=file]') as HTMLInputElement;
  const file = new File(['abc'], 'metainfo2.txt');
  Object.defineProperty(file, 'arrayBuffer', {
    value: () => Promise.resolve(new Uint8Array([97, 98, 99]).buffer)
  });
  await fireEvent.change(picker, { target: { files: [file] } });
  expect(await screen.findByText(m['manifest.seen']())).toBeTruthy();
  expect(inspect).toHaveBeenCalledWith('garage-id', [97, 98, 99], '17216', null);
  expect(screen.getByText(m['availability.no_path']())).toBeTruthy();
  expect(screen.getByText(m['manifest.absent'](), { exact: false })).toBeTruthy();
  await fireEvent.input(variant, { target: { value: '17250' } });
  expect(screen.queryByText(m['manifest.seen']())).toBeNull();
  await fireEvent.change(picker, { target: { files: [new File(['x'], 'hashes.txt')] } });
  expect(await screen.findByText(m['error.mst2_header']())).toBeTruthy();
  expect(inspect).toHaveBeenCalledTimes(1);
});

it('requires the matching nested firmware after a Delphi index and can start over', async () => {
  const sha256 = 'e'.repeat(64);
  const inspect = vi
    .spyOn(commands, 'inspectMst2')
    .mockResolvedValueOnce({
      status: 'ok',
      data: { index: { sha256, folders: { '17245': 'STD2Nav_EU_VW' } } }
    })
    .mockResolvedValueOnce({ status: 'error', error: { code: 'mst2_index_mismatch', params: {} } });
  const { container } = render(ManifestCheck, { carId: 'garage-id' });
  const picker = container.querySelector('input[type=file]') as HTMLInputElement;
  const file = new File(['x'], 'metainfo2.txt');
  Object.defineProperty(file, 'arrayBuffer', {
    value: () => Promise.resolve(new Uint8Array([120]).buffer)
  });
  await fireEvent.change(picker, { target: { files: [file] } });
  expect(await screen.findByText('17245 · STD2Nav_EU_VW')).toBeTruthy();
  expect(screen.queryByText(m['availability.documented']())).toBeNull();
  await fireEvent.change(picker, { target: { files: [file] } });
  expect(await screen.findByText(m['error.mst2_index_mismatch']())).toBeTruthy();
  expect(inspect).toHaveBeenLastCalledWith('garage-id', [120], '', sha256);
  await fireEvent.click(screen.getByText(m['manifest.reset']()));
  expect(screen.queryByText(m['manifest.index']())).toBeNull();
});
