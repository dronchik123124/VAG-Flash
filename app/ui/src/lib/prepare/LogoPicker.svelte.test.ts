import { commands } from '#lib/ipc/index.ts';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { it, expect, vi } from 'vitest';
import LogoPicker from './LogoPicker.svelte';

it('selects all stations, preserves hidden choices and saves the subset', async () => {
  const user = userEvent.setup();
  localStorage.clear();
  vi.spyOn(commands, 'stationPreviews').mockResolvedValue({
    status: 'ok',
    data: ['Alpha', 'Beta'].map((station) => ({ station, file: station + '.png', image: '' }))
  });
  render(LogoPicker);
  await user.click(screen.getByText('Choose station logos'));
  await user.click(await screen.findByText('Select all'));
  expect(screen.getByLabelText('Alpha')).toBeChecked();
  await user.type(screen.getByRole('searchbox'), 'bet');
  expect(screen.queryByText('Alpha')).toBeNull();
  await user.click(screen.getByText('Beta'));
  await user.click(screen.getByText('Save selection'));
  expect(JSON.parse(localStorage.getItem('station-logos-v1') ?? '[]')).toEqual(['Alpha.png']);
  vi.restoreAllMocks();
});
