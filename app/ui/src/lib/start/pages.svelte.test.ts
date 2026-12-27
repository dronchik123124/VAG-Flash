import { focus } from '#lib/ai/focus.svelte.ts';
import { catalog } from '#lib/catalog.svelte.ts';
import { garage, type Car } from '#lib/garage/garage.svelte.ts';
import { commands } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { goto } from '$app/navigation';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import GuidesPage from '../../routes/(app)/guides/+page.svelte';
import SettingsPage from '../../routes/(app)/settings/+page.svelte';
import StartPage from '../../routes/(app)/start/+page.svelte';
import { load } from '../../routes/+page.ts';
import { start } from './start.svelte.ts';

vi.mock('$app/navigation', () => ({ goto: vi.fn(), afterNavigate: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('#lib/ipc/index.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/ipc/index.ts')>()),
  inTauri: true
}));

beforeEach(() => {
  vi.spyOn(garage, 'load').mockResolvedValue();
});

afterEach(() => {
  garage.cars = [];
  catalog.info = null;
  focus.wantedGuide = null;
  start.hidden = false;
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

it('leads a newcomer to the firmware guide and to adding a car', async () => {
  const user = userEvent.setup();
  render(StartPage);
  await user.click(screen.getByRole('button', { name: m['start.step1_action']() }));
  expect(focus.wantedGuide).toBe('find-train/generic');
  expect(goto).toHaveBeenLastCalledWith('/(app)/guides');
  // Nothing can be chosen before there is a car.
  expect(screen.queryByRole('button', { name: m['start.step3_action']() })).toBeNull();
  await user.click(screen.getByRole('button', { name: m['start.step2_action']() }));
  expect(goto).toHaveBeenLastCalledWith('/(app)/garage/new');
});

it('offers the next step once there is a car', async () => {
  const user = userEvent.setup();
  garage.cars = [{ id: 'car', name: 'Golf', train: 'MST2_EU_VW_ZR_P0478T' } as Car];
  render(StartPage);
  await user.click(screen.getByRole('button', { name: m['start.step3_action']() }));
  expect(goto).toHaveBeenLastCalledWith('/(app)/prepare');
});

it('opens the guide another page asked for', async () => {
  const title = { en: 'Which card to take', uk: 'Яку картку взяти' };
  vi.spyOn(commands, 'getExpertMode').mockResolvedValue(false);
  vi.spyOn(commands, 'catalogGlossary').mockResolvedValue([]);
  vi.spyOn(commands, 'catalogGuides').mockResolvedValue([
    {
      id: 'card/choose',
      title,
      applies_to: {},
      sources: [{ url: 'https://example.org/' }],
      checked: '2026-12-27',
      steps: [
        { id: 'a', text: { en: 'Take a separate card', uk: '' }, type: 'prepare', sources: [] }
      ]
    }
  ] as Awaited<ReturnType<typeof commands.catalogGuides>>);
  catalog.info = { version: '1', origin: 'embedded', check: 'current', checked_at: null };
  vi.spyOn(commands, 'catalogGuideQr').mockResolvedValue(null);
  focus.wantedGuide = 'card/choose';
  render(GuidesPage);
  expect((await screen.findAllByText('Take a separate card')).length).toBeGreaterThan(0);
  expect(focus.wantedGuide).toBeNull();
});

it('says when the app is too old for the published catalog', async () => {
  const user = userEvent.setup();
  catalog.info = {
    version: '2026-12-26.1',
    origin: 'embedded',
    check: 'pending',
    checked_at: null
  };
  const check = vi.spyOn(commands, 'catalogCheck').mockResolvedValue({
    version: '2026-12-26.1',
    origin: 'embedded',
    check: 'app_too_old',
    checked_at: '2026-12-27T10:00:00Z'
  });
  vi.spyOn(commands, 'getExpertMode').mockResolvedValue(false);
  render(SettingsPage);
  expect(screen.getByText(m['catalog.pending']())).toBeInTheDocument();
  await user.click(screen.getAllByRole('button', { name: m['updates.check']() })[1] as HTMLElement);
  expect(check).toHaveBeenCalledOnce();
  expect(await screen.findByText(m['catalog.app_too_old']())).toBeInTheDocument();
});

it('leaves the menu when skipped and comes back from Settings', async () => {
  const user = userEvent.setup();
  const save = vi.spyOn(commands, 'setStartHidden').mockResolvedValue({ status: 'ok', data: null });
  vi.spyOn(commands, 'getExpertMode').mockResolvedValue(false);
  const page = render(StartPage);
  await user.click(screen.getByRole('button', { name: m['start.skip']() }));
  expect(save).toHaveBeenLastCalledWith(true);
  expect(start.hidden).toBe(true);
  expect(goto).toHaveBeenLastCalledWith('/(app)/garage');
  page.unmount();

  render(SettingsPage);
  const shown = screen.getByRole('switch', { name: m['settings.show_start']() });
  expect(shown).toHaveAttribute('aria-checked', 'false');
  await user.click(shown);
  expect(save).toHaveBeenLastCalledWith(false);
  expect(start.hidden).toBe(false);
});

it('opens the garage first once the introduction was skipped', async () => {
  const hidden = vi.spyOn(commands, 'getStartHidden').mockResolvedValue(false);
  await expect(load()).rejects.toMatchObject({ location: '/(app)/start' });
  hidden.mockResolvedValue(true);
  await expect(load()).rejects.toMatchObject({ location: '/(app)/garage' });
});
