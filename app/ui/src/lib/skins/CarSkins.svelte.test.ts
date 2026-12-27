import { focus } from '#lib/ai/focus.svelte.ts';
import { catalog } from '#lib/catalog.svelte.ts';
import { commands, type SkinView_Serialize as View } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { goto } from '$app/navigation';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import CarSkins from './CarSkins.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('#lib/ipc/index.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/ipc/index.ts')>()),
  inTauri: true
}));

function skin(id: string, fit: View['fit'], state: View['skin']['state'] = 'unclear'): View {
  const text = { en: id, uk: id };
  return {
    fit,
    skin: {
      id,
      name: text,
      summary: { en: '', uk: '' },
      state,
      trains: [],
      page: `https://example.org/${id}`,
      sources: [],
      checked: '2026-12-26'
    }
  };
}

beforeEach(() => {
  catalog.info = { version: '1', origin: 'embedded', check: 'current', checked_at: null };
});

afterEach(() => {
  catalog.info = null;
  focus.wantedGuide = null;
  vi.restoreAllMocks();
});

it('shows what fits the firmware and keeps the rest apart', async () => {
  const find = vi
    .spyOn(commands, 'catalogSkins')
    .mockResolvedValue([
      skin('mine', 'same_release'),
      skin('patched', 'unknown_release', 'patched'),
      skin('older', 'other_release'),
      skin('foreign', 'other_unit')
    ]);
  render(CarSkins, { train: 'MST2_EU_VW_ZR_P0480T' });
  expect(await screen.findByText(`${m['skins.title']()} (2)`)).toBeInTheDocument();
  expect(find).toHaveBeenCalledWith('MST2_EU_VW_ZR_P0480T');
  expect(screen.queryByText('foreign')).toBeNull();
  const other = screen.getByText(`${m['skins.other_release']()} (1)`).closest('details');
  expect(within(other as HTMLElement).getByText('older')).toBeInTheDocument();
  expect(within(other as HTMLElement).queryByText('mine')).toBeNull();
  // Archives with protection patches are named but not linked.
  expect(screen.getAllByText(m['skins.open']())).toHaveLength(2);
});

it('says when nothing fits and leads to the guide', async () => {
  const user = userEvent.setup();
  vi.spyOn(commands, 'catalogSkins').mockResolvedValue([skin('foreign', 'other_unit')]);
  render(CarSkins, { train: 'MHI2_ER_AUG22_K2161' });
  expect(await screen.findByText(m['skins.none']())).toBeInTheDocument();
  await user.click(screen.getByText(m['skins.own']()));
  expect(focus.wantedGuide).toBe('skins/own-skin');
  expect(goto).toHaveBeenCalledWith('/(app)/guides');
});
