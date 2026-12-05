import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { LibraryRow } from './library.ts';
import LibraryTable from './LibraryTable.svelte';

function row(overrides: Partial<LibraryRow> = {}): LibraryRow {
  return {
    id: 'maps_eu',
    name: 'Maps Europe',
    retired: false,
    kind: 'Maps',
    version: '2026.1',
    size: '12.5 GB',
    bytes: 12_500_000_000,
    state: 'catalog',
    stateLabel: 'Verified by catalog',
    stateTone: 'success',
    checkedAt: '5 Dec 2026',
    lastUsed: '5 Dec 2026',
    missing: [],
    ...overrides
  };
}

function setup(rows: LibraryRow[], checkingId: string | null = null) {
  const props = { rows, checkingId, onverify: vi.fn(), onreveal: vi.fn(), ondelete: vi.fn() };
  render(LibraryTable, props);
  return { ...props, user: userEvent.setup() };
}

describe('LibraryTable', () => {
  it('shows a row per package with its state', () => {
    setup([row(), row({ id: 'old', name: 'old', retired: true, missing: ['a.7z.002'] })]);
    const maps = screen.getByRole('row', { name: /Maps Europe/ });
    expect(within(maps).getByText('Verified by catalog')).toBeInTheDocument();
    expect(within(maps).getByText('12.5 GB')).toBeInTheDocument();
    expect(within(maps).getByText('Checked 5 Dec 2026')).toBeInTheDocument();
    const old = screen.getByRole('row', { name: /old/ });
    expect(within(old).getByText('No longer in the catalog')).toBeInTheDocument();
    expect(within(old).getByText(/Missing files: a\.7z\.002/)).toBeInTheDocument();
  });

  it('passes verify and reveal through', async () => {
    const { user, onverify, onreveal } = setup([row()]);
    await user.click(screen.getByRole('button', { name: 'Verify again' }));
    await user.click(screen.getByRole('button', { name: 'Show in folder' }));
    expect(onverify).toHaveBeenCalledWith('maps_eu');
    expect(onreveal).toHaveBeenCalledWith('maps_eu');
  });

  it('asks before deleting and names the package', async () => {
    const { user, ondelete } = setup([row()]);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(ondelete).not.toHaveBeenCalled();
    const dialog = await screen.findByRole('dialog', { name: 'Delete Maps Europe?' });
    expect(dialog).toHaveAccessibleDescription(/12\.5 GB/);
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(ondelete).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await user.click(await screen.findByRole('button', { name: 'Delete package' }));
    expect(ondelete).toHaveBeenCalledExactlyOnceWith('maps_eu');
  });

  it('allows one check at a time and keeps the checked package', () => {
    setup([row(), row({ id: 'fw', name: 'Firmware' })], 'maps_eu');
    for (const button of screen.getAllByRole('button', { name: 'Verify again' })) {
      expect(button).toBeDisabled();
    }
    const [mapsDelete, fwDelete] = screen.getAllByRole('button', { name: 'Delete' });
    expect(mapsDelete).toBeDisabled();
    expect(fwDelete).toBeEnabled();
  });
});
