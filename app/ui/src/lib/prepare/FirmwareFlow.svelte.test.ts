import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ai } from '#lib/ai/ai.svelte.ts';
import { catalog } from '#lib/catalog.svelte.ts';
import { drives } from '#lib/drives/drives.svelte.ts';
import { garage, type Car } from '#lib/garage/garage.svelte.ts';
import CarEditor from '#lib/garage/CarEditor.svelte';
import CarCard from '#lib/garage/CarCard.svelte';
import { commands, IpcError } from '#lib/ipc/index.ts';
import { i18n } from '#lib/i18n.svelte.ts';
import { m } from '#lib/paraglide/messages.js';
import { browserImport } from '#lib/library/browserImport.svelte.ts';
import { initialView } from '#lib/library/browserImport.ts';
import PreparePage from '../../routes/(app)/prepare/+page.svelte';
import DownloadStep from './DownloadStep.svelte';
import { prepare, type RecipeView } from './prepare.svelte.ts';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('#lib/ipc/index.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/ipc/index.ts')>()),
  inTauri: true
}));

const train = 'MHI2_ER_AUG22_S2116';
const target = 'MHI2_ER_AUG22_K2161';
const car: Car = {
  id: 'test',
  name: 'Test Audi',
  train,
  mu_version: 'MU0333',
  brand: null,
  year: null,
  model: null,
  hardware_part_number: null,
  notes: '',
  created: '',
  updated: ''
};
const recipe: RecipeView = {
  target_build: 'K2161',
  firmware_path: ['K2161 (MU1)', 'K3344 (MU2)'],
  firmware_target: target,
  firmware_size: '2 GB',
  drives: [],
  warnings: [],
  up_to_date: [],
  procedures: [],
  packages: [
    {
      id: 'fw',
      kind: 'firmware',
      version: 'import',
      reason: 'goal',
      name: null,
      role: 'firmware',
      manual_logos: false,
      expert_only: false,
      files: [{ name: 'stock.zip', size: null, checksum: true }]
    }
  ]
};
beforeEach(() => {
  vi.spyOn(commands, 'setLocale').mockResolvedValue({ status: 'ok', data: null });
  vi.spyOn(ai, 'load').mockResolvedValue(true);
  vi.spyOn(drives, 'load').mockResolvedValue();
  vi.spyOn(garage, 'load').mockResolvedValue();
  vi.spyOn(prepare, 'load').mockResolvedValue();
});
afterEach(async () => {
  prepare.reset();
  garage.cars = [];
  catalog.info = null;
  catalog.families = [];
  browserImport.dismiss();
  await i18n.set('en');
  vi.restoreAllMocks();
});

it('adds a unit, displays the recommendation, and plans the selected firmware goal', async () => {
  const user = userEvent.setup();
  catalog.info = { version: 'test', origin: 'embedded' };
  catalog.families = [
    {
      id: 'mib2_high',
      name: { en: 'MIB2 High', uk: 'MIB2 High' },
      supported: true,
      prefixes: ['MHI2'],
      suppliers: [],
      sources: [],
      checked: '2026-12-16'
    }
  ];
  vi.spyOn(commands, 'decodeTrain').mockResolvedValue({
    status: 'ok',
    data: {
      canonical: train,
      prefix: 'MHI2',
      family: 'mib2_high',
      supplier: 'harman_aisin',
      region: 'ER',
      brand: 'AUG22',
      platform: null,
      build: 'S2116',
      raw_parts: []
    }
  });
  vi.spyOn(commands, 'checkMuVersion').mockResolvedValue({ status: 'ok', data: 'MU0333' });
  const save = vi.spyOn(commands, 'garageCreate').mockResolvedValue({ status: 'ok', data: car });
  const status = vi.spyOn(commands, 'trainFirmwareStatus').mockResolvedValue({
    status: { kind: 'newer_known', build: 'K2161' },
    mu: 'MU0333',
    series: null,
    notice: null
  });
  vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
    status: 'ok',
    data: { available: ['firmware'], blocked: null, alpine_firmware_unavailable: false }
  });
  const plan = vi.spyOn(commands, 'preparePlan').mockResolvedValue({ status: 'ok', data: recipe });
  const editor = render(CarEditor);
  await user.type(screen.getByRole('textbox', { name: /^Name/ }), car.name);
  await user.type(screen.getByRole('textbox', { name: /^Train/ }), train);
  await user.type(screen.getByRole('textbox', { name: /^MU version/ }), 'MU0333');
  expect(await screen.findByText('S2116')).toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Save car' }));
  expect(save).toHaveBeenCalledWith(expect.objectContaining({ train, mu_version: 'MU0333' }));
  editor.unmount();
  const card = render(CarCard, { car, onedit: vi.fn(), ondelete: vi.fn() });
  expect(await screen.findByText(/K2161/)).toBeInTheDocument();
  expect(status).toHaveBeenCalledWith(train, 'MU0333', null);
  await user.click(screen.getByRole('button', { name: m['garage.prepare']() }));
  card.unmount();
  render(PreparePage);
  await user.click(await screen.findByRole('checkbox', { name: 'Firmware update' }));
  await user.click(screen.getByRole('button', { name: 'Show the recipe' }));
  expect(plan).toHaveBeenCalledWith(car.id, ['firmware']);
  expect(await screen.findByText(new RegExp(target))).toBeInTheDocument();
  expect(screen.getByText(/K2161 .* → K3344/)).toBeInTheDocument();
  expect(screen.getByText(m['prepare.recipe_checksum']())).toBeInTheDocument();
});

it('explains why Alpine is limited to non-firmware goals', async () => {
  vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
    status: 'ok',
    data: { available: ['maps'], blocked: null, alpine_firmware_unavailable: true }
  });
  prepare.forCar('alpine');
  render(PreparePage);
  expect(await screen.findByText(m['prepare.alpine_unavailable']())).toBeInTheDocument();
  expect(screen.getAllByRole('checkbox')).toHaveLength(1);
  expect(screen.queryByRole('checkbox', { name: 'Firmware update' })).toBeNull();
});

it.each(['en', 'uk'] as const)(
  'keeps manual import available after an outage in %s',
  async (locale) => {
    await i18n.set(locale);
    const user = userEvent.setup();
    prepare.job = {
      id: 'job',
      car_id: car.id,
      train_before: train,
      goals: ['firmware'],
      expert: false,
      stage: 'download',
      recipe,
      files: [],
      logo_files: null,
      drives: [],
      steps_done: [],
      created: '',
      updated: '',
      finished: null,
      outcome: null
    };
    prepare.pending = [
      {
        package: 'fw',
        file: 'stock.zip',
        size: null,
        error: null,
        browser: ['mibsolution', 'mibvault'].map((source) => ({
          source,
          url: 'https://example.org'
        }))
      }
    ];
    const start = vi.spyOn(browserImport, 'start').mockResolvedValue(false);
    const refresh = vi.spyOn(prepare, 'refreshFiles').mockResolvedValue();
    render(DownloadStep);
    await user.click(screen.getByRole('button', { name: /MIB Solution/ }));
    expect(start).toHaveBeenCalledWith(
      expect.objectContaining({ jobId: 'job', sourceId: 'mibsolution', chooseOnly: false })
    );
    browserImport.view = { ...initialView('stock.zip', null), fallback: true };
    expect(await screen.findByText(m['library.import_fallback']())).toBeInTheDocument();
    browserImport.view = { ...initialView('stock.zip', null), phase: 'inspecting' };
    expect(await screen.findByText(m['library.import_inspecting']())).toBeInTheDocument();
    browserImport.view = { ...initialView('stock.zip', null), phase: 'failed' };
    browserImport.error = new IpcError({ code: 'firmware_sources_unavailable', params: {} });
    expect(await screen.findByText(m['error.firmware_sources_unavailable']())).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /MIB Vault/ }));
    expect(start).toHaveBeenLastCalledWith(
      expect.objectContaining({ jobId: 'job', sourceId: 'mibvault' })
    );
    start.mockResolvedValue(true);
    await user.click(screen.getByRole('button', { name: m['library.import_choose_file']() }));
    expect(start).toHaveBeenLastCalledWith(
      expect.objectContaining({ jobId: 'job', chooseOnly: true })
    );
    await waitFor(() => {
      expect(refresh).toHaveBeenCalledOnce();
    });
  }
);
