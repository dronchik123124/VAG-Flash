import { commands } from '#lib/ipc/index.ts';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { it, expect, vi } from 'vitest';
import RadioBuilder from './RadioBuilder.svelte';

it('requests the selected radio format and reports only a completed copy', async () => {
  const user = userEvent.setup();
  const build = vi
    .spyOn(commands, 'buildRadioDatabase')
    .mockResolvedValueOnce({
      status: 'ok',
      data: { logos: 2, stations: 3, missing_pi: 1, skipped: 2, conflicts: 0, revision: '8' }
    })
    .mockResolvedValueOnce({ status: 'error', error: { code: 'cancelled', params: {} } });
  render(RadioBuilder);
  await user.click(screen.getByText('Build a Ukrainian station database'));
  await user.selectOptions(screen.getByRole('combobox'), 'mh2p');
  const start = screen.getByText('Choose files and build a copy');
  await user.click(start);
  expect(build.mock.calls[0]?.[0]).toBe(true);
  expect(await screen.findByText(/revision 8/)).toBeInTheDocument();
  await user.click(start);
  expect(screen.queryByText(/revision 8/)).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
  vi.restoreAllMocks();
});
