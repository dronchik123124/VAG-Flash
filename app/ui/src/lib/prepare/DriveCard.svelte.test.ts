import { drives, type Drive } from '#lib/drives/drives.svelte.ts';
import type { JobView_Serialize as JobView } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import DriveCard from './DriveCard.svelte';
import { prepare } from './prepare.svelte.ts';

const planned = {
  index: 0,
  roles: ['maps' as const],
  label: 'MAPS',
  filesystem: 'fat32' as const,
  mode: 'clean' as const,
  cluster_size: 4096,
  packages: ['maps'],
  required_size: 1000,
  max_size: null,
  sizes_complete: true,
  writable: true
};

function card(overrides: Partial<Drive> = {}): Drive {
  return {
    id: 'disk4',
    model: 'SD Reader',
    size: 32_000_000_000,
    label: 'NAVI',
    ...overrides
  } as Drive;
}

function job(done: boolean): JobView {
  return {
    id: 'job',
    outcome: null,
    files: [],
    drives: done ? [{ index: 0, manual: false }] : []
  } as unknown as JobView;
}

const backup = () =>
  screen.getByRole<HTMLInputElement>('checkbox', { name: m['prepare.card_backup_confirm']() });

beforeEach(() => {
  prepare.job = job(false);
  drives.drives = [card()];
});

afterEach(() => {
  prepare.reset();
  prepare.job = null;
  drives.drives = [];
  vi.restoreAllMocks();
});

it('forgets the promise of a backup when another card takes the place of the picked one', async () => {
  const user = userEvent.setup();
  render(DriveCard, { planned });
  await user.selectOptions(screen.getByRole('combobox'), 'disk4');
  await user.click(backup());
  expect(backup()).toBeChecked();

  // The reader stays the same device; only the name shows it is another card.
  drives.drives = [card({ label: 'FAMILY' })];
  await tick();
  expect(screen.getByRole('combobox')).toHaveValue('');
  await user.selectOptions(screen.getByRole('combobox'), 'disk4');
  expect(backup()).not.toBeChecked();
});

it('keeps the picked card while it is only unmounted', async () => {
  const user = userEvent.setup();
  render(DriveCard, { planned });
  await user.selectOptions(screen.getByRole('combobox'), 'disk4');
  await user.click(backup());
  drives.drives = [card({ label: null })];
  await tick();
  expect(screen.getByRole('combobox')).toHaveValue('disk4');
  expect(backup()).toBeChecked();
});

it('says a written card is ready and writes it again only when asked', async () => {
  const user = userEvent.setup();
  prepare.job = job(true);
  render(DriveCard, { planned });
  expect(screen.getByText(m['prepare.drive_ready']())).toBeInTheDocument();
  expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: m['prepare.drive_again']() }));
  expect(screen.getByRole('combobox')).toBeInTheDocument();
});

it('does not take a card that is too small', async () => {
  const user = userEvent.setup();
  drives.drives = [card({ size: 500 })];
  render(DriveCard, { planned });
  await user.selectOptions(screen.getByRole('combobox'), 'disk4');
  expect(screen.getByText(m['error.prepare_drive_too_small']())).toBeInTheDocument();
  expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
});
