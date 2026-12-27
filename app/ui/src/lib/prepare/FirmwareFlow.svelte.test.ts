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
import LibraryPage from '../../routes/(app)/library/+page.svelte';
import { library } from '#lib/library/library.svelte.ts';
import DownloadStep from './DownloadStep.svelte';
import RecipePanel from './RecipePanel.svelte';
import { prepare, type JobView, type RecipeView } from './prepare.svelte.ts';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
  }
}));
vi.mock('#lib/ipc/index.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/ipc/index.ts')>()),
  inTauri: true
}));

const train = 'MHI2_ER_AUG22_S2116';
const target = 'MHI2_ER_AUG22_K2161';
const audi = {
  canonical: train,
  prefix: 'MHI2',
  family: 'mib2_high',
  supplier: 'harman_aisin',
  region: 'ER',
  brand: 'AUG22',
  suggested_brand: 'audi' as const,
  platform: null,
  build: 'S2116',
  raw_parts: []
};
const car: Car = {
  id: 'test',
  name: 'Test Audi',
  train,
  mu_version: 'MU0333',
  brand: null,
  year: null,
  model: null,
  hardware_version: null,
  navigation: null,
  nav_button: null,
  component_versions: {},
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
      release: null,
      checked: null,
      expert_only: false,
      files: [{ name: 'stock.zip', size: null, checksum: true }]
    }
  ]
};
beforeEach(() => {
  vi.spyOn(commands, 'setLocale').mockResolvedValue({ status: 'ok', data: null });
  vi.spyOn(commands, 'catalogSkins').mockResolvedValue([]);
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

it('updates the brand from the train until the user chooses one', async () => {
  const user = userEvent.setup();
  const vw = {
    ...audi,
    canonical: 'MHI2_ER_VWG11_K4526',
    brand: 'VWG11',
    suggested_brand: 'volkswagen' as const,
    build: 'K4526'
  };
  const seat = {
    ...audi,
    canonical: 'MHI2_ER_SEG11_P4709',
    brand: 'SEG11',
    suggested_brand: null,
    build: 'P4709'
  };
  vi.spyOn(commands, 'decodeTrain').mockImplementation((input) => {
    const data = [vw, audi, seat].find((unit) => unit.canonical === input);
    return Promise.resolve(
      data
        ? { status: 'ok', data }
        : { status: 'error', error: { code: 'train_missing_brand', params: {} } }
    );
  });
  render(CarEditor);
  const brand = screen.getByRole('combobox', { name: 'Brand' });
  const field = screen.getByRole('textbox', { name: /^Train/ });
  await user.click(field);
  await user.paste(vw.canonical);
  expect(brand).toHaveValue('volkswagen');
  expect(screen.getByText('VWG11')).toBeInTheDocument();
  await user.keyboard('{Control>}a{/Control}');
  await user.paste('MHI2_ER');
  expect(brand).toHaveValue('');
  await user.clear(field);
  await user.paste(train);
  expect(brand).toHaveValue('audi');
  await user.clear(field);
  expect(brand).toHaveValue('');
  await user.paste(seat.canonical);
  expect(brand).toHaveValue('');
  await user.selectOptions(brand, 'cupra');
  await user.clear(field);
  await user.paste(vw.canonical);
  expect(brand).toHaveValue('cupra');
});

it('previews a catalog archive without saving its train or inventing an installed MU', async () => {
  const user = userEvent.setup();
  const canonical = 'MST2_US_VW_P0216D';
  vi.spyOn(commands, 'decodeTrain').mockImplementation((input) =>
    Promise.resolve({
      status: 'ok',
      data: {
        ...audi,
        canonical,
        prefix: 'MST2',
        family: 'mib2_standard',
        supplier: 'delphi',
        region: 'US',
        brand: 'VW',
        suggested_brand: 'volkswagen',
        build: 'P0216D',
        catalog_build: {
          archive_preview: input.endsWith('.zip'),
          mu: 'MU0597',
          sources: [
            {
              url: 'https://static.nhtsa.gov/odi/tsbs/2015/MC-10122159-9999.pdf#page=4',
              kind: 'manufacturer'
            }
          ],
          conflict: false
        }
      }
    })
  );
  vi.spyOn(commands, 'checkMuVersion').mockResolvedValue({ status: 'ok', data: 'MU0617' });
  render(CarEditor);
  const field = screen.getByRole('textbox', { name: /^Train/ });
  const mu = screen.getByRole('textbox', { name: /^MU version/ });
  const save = screen.getByRole('button', { name: 'Save and choose an update' });
  await user.click(field);
  await user.paste(canonical + '.zip');
  expect(await screen.findByText(m['garage.archive_preview']({ train: canonical }))).toBeVisible();
  expect(screen.getByText('MU0597')).toBeVisible();
  expect(mu).toHaveValue('');
  expect(save).toBeDisabled();
  await user.click(screen.getByText(/Build sources/));
  expect(screen.getByText(/static.nhtsa.gov/)).toBeVisible();
  expect(screen.getByText(/Manufacturer document/)).toBeVisible();
  await user.clear(field);
  await user.paste(canonical);
  expect(save).toBeEnabled();
  await user.click(mu);
  await user.paste('0617');
  expect(await screen.findByText(m['garage.status_conflict']())).toBeVisible();
  expect(mu).toHaveValue('0617');
});

it('keeps the saved brand when decoding a car on open', async () => {
  vi.spyOn(garage, 'get').mockResolvedValue({ ...car, brand: 'skoda', mu_version: null });
  vi.spyOn(commands, 'prepareList').mockResolvedValue({ status: 'ok', data: [] });
  vi.spyOn(commands, 'decodeTrain').mockResolvedValue({ status: 'ok', data: audi });
  render(CarEditor, { id: car.id });
  expect(await screen.findByText('AUG22')).toBeInTheDocument();
  expect(screen.getByRole('combobox', { name: 'Brand' })).toHaveValue('skoda');
});

it('adds a unit, displays the recommendation, and plans the selected firmware goal', async () => {
  const user = userEvent.setup();
  catalog.info = { version: 'test', origin: 'embedded', check: 'pending', checked_at: null };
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
  vi.spyOn(commands, 'decodeTrain').mockResolvedValue({ status: 'ok', data: audi });
  vi.spyOn(commands, 'checkMuVersion').mockResolvedValue({ status: 'ok', data: 'MU0333' });
  const save = vi.spyOn(commands, 'garageCreate').mockResolvedValue({ status: 'ok', data: car });
  const status = vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
    status: 'ok',
    data: {
      cards: [{ goal: 'firmware', state: 'update', package: null }],
      route: [
        {
          train: target,
          mu: null,
          sources: [],
          checked: null,
          latest: false,
          conflict: false,
          size: null,
          warnings: [],
          digest: null,
          transition: 'documented',
          checksum: false,
          media: null,
          filesystem: null,
          evidence: []
        }
      ],
      candidates: [],
      available: ['firmware'],
      blocked: null,
      maps: [],
      notice: null,
      delphi: false,
      alpine_firmware_unavailable: false,
      firmware: {
        confidence: 'documented',
        release: {
          train: target,
          mu: null,
          sources: [],
          checked: null,
          latest: false,
          conflict: false,
          size: null,
          warnings: [],
          digest: null,
          transition: 'documented',
          checksum: false,
          media: null,
          filesystem: null,
          evidence: []
        }
      },
      newest_listed: null,
      maps_installed: null
    }
  });
  const plan = vi.spyOn(commands, 'preparePlan').mockResolvedValue({ status: 'ok', data: recipe });
  const editor = render(CarEditor);
  await user.type(screen.getByRole('textbox', { name: /^Name/ }), car.name);
  await user.type(screen.getByRole('textbox', { name: /^Train/ }), train);
  await user.type(screen.getByRole('textbox', { name: /^MU version/ }), 'MU0333');
  expect(await screen.findByText('S2116')).toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Save and choose an update' }));
  expect(save).toHaveBeenCalledWith(
    expect.objectContaining({ train, mu_version: 'MU0333', brand: 'audi' })
  );
  editor.unmount();
  const card = render(CarCard, { car, onedit: vi.fn(), ondelete: vi.fn() });
  expect((await screen.findAllByText(/K2161/)).length).toBeGreaterThan(0);
  const answer = screen.getByText(m['firmware_status.title']()).parentElement;
  expect(answer).toHaveTextContent(target);
  expect(answer).toHaveTextContent(m['firmware_status.documented']());
  expect(status).toHaveBeenCalledWith(car.id);
  await user.click(screen.getByRole('button', { name: m['garage.prepare']() }));
  card.unmount();
  render(PreparePage);
  await user.click(await screen.findByRole('checkbox', { name: 'Firmware update' }));
  await user.click(screen.getByRole('button', { name: 'Show the plan' }));
  expect(plan).toHaveBeenCalledWith(car.id, ['firmware'], []);
  expect((await screen.findAllByText(new RegExp(target))).length).toBeGreaterThan(0);
  expect(screen.getByText(/K2161 .* → K3344/)).toBeInTheDocument();
  expect(screen.getByText(m['prepare.recipe_checksum']())).toBeInTheDocument();
});

it('explains why Alpine is limited to non-firmware goals', async () => {
  vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
    status: 'ok',
    data: {
      cards: [
        { goal: 'maps', state: 'available', package: null },
        { goal: 'firmware', state: 'no_path', package: null }
      ],
      candidates: [],
      route: [],
      available: ['maps'],
      blocked: null,
      maps: [],
      notice: null,
      delphi: false,
      alpine_firmware_unavailable: true,
      firmware: null,
      newest_listed: null,
      maps_installed: null
    }
  });
  prepare.forCar('alpine');
  render(PreparePage);
  expect(await screen.findByText(m['prepare.alpine_unavailable']())).toBeInTheDocument();
  expect(screen.getAllByRole('checkbox')).toHaveLength(2);
  expect(screen.queryByRole('checkbox', { name: 'Firmware update' })).toBeDisabled();
});

it.each(['en', 'uk'] as const)(
  'keeps manual import available after an outage in %s',
  async (locale) => {
    await i18n.set(locale);
    const user = userEvent.setup();
    prepare.job = {
      id: 'job',
      unpacked: null,
      journey: null,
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
    expect(screen.getByText(m['prepare.mirror_size']({ size: '2 GB' }))).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /MIB Solution/ }));
    expect(start).toHaveBeenCalledWith(
      expect.objectContaining({ jobId: 'job', sourceId: 'mibsolution', chooseOnly: false })
    );
    // The mocked start does not record the owner; the real one does.
    browserImport.jobId = 'job';
    browserImport.view = { ...initialView('stock.zip', null), fallback: true };
    expect(await screen.findByText(m['library.import_fallback']())).toBeInTheDocument();
    browserImport.jobId = 'another job';
    await waitFor(() => {
      expect(screen.queryByText(m['library.import_fallback']())).toBeNull();
    });
    browserImport.jobId = 'job';
    browserImport.view = { ...initialView('stock.zip', null), phase: 'inspecting' };
    expect(await screen.findByText(m['library.import_inspecting']())).toBeInTheDocument();
    browserImport.view = { ...initialView('stock.zip', null), phase: 'failed' };
    browserImport.error = new IpcError({ code: 'firmware_sources_unavailable', params: {} });
    expect(await screen.findByText(m['error.firmware_sources_unavailable']())).toBeInTheDocument();
    prepare.carId = car.id;
    prepare.deliveryResult(prepare.job, 'fw', 'firmware_sources_unavailable');
    expect(prepare.interruptedJob(train, 'fw', target)).toBe('job');
    expect(prepare.interruptedJob(train, 'fw', 'other')).toBeUndefined();
    prepare.carId = 'different';
    expect(prepare.interruptedJob(train, 'fw', target)).toBeUndefined();
    prepare.carId = car.id;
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
      expect(prepare.interruptedJob(train, 'fw', target)).toBeUndefined();
    });
  }
);

it('selects the regional map without enabling Delphi firmware', async () => {
  const user = userEvent.setup();
  const maps = ['full', 'east', 'central'].map((id) => ({
    version: '2710',
    reason: 'goal' as const,
    files: [{ name: 'maps.7z', size: 100, checksum: false }],
    role: 'maps' as const,
    manual_logos: false,
    release: null,
    checked: null,
    expert_only: false,
    kind: 'maps' as const,
    id,
    name: { en: id, uk: id }
  }));
  vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
    status: 'ok',
    data: {
      cards: [
        { goal: 'firmware', state: 'unconfirmed', package: null },
        { goal: 'maps', state: 'available', package: null },
        { goal: 'logos', state: 'available', package: null },
        { goal: 'poi', state: 'available', package: null },
        { goal: 'station_database', state: 'need_revision', package: null }
      ],
      candidates: [],
      route: [],
      available: ['maps', 'logos', 'poi'],
      maps,
      notice: null,
      delphi: true,
      blocked: null,
      alpine_firmware_unavailable: false,
      firmware: null,
      newest_listed: null,
      maps_installed: null
    }
  });
  const plan = vi.spyOn(commands, 'preparePlan').mockResolvedValue({ status: 'ok', data: recipe });
  prepare.forCar('touran');
  render(PreparePage);
  await user.click(await screen.findByRole('checkbox', { name: m['prepare.goal_maps']() }));
  await user.selectOptions(
    screen.getByRole('combobox', { name: m['prepare.map_region']() }),
    'east'
  );
  expect(screen.getByText(m['availability.need_revision']())).toBeInTheDocument();
  expect(screen.queryByRole('checkbox', { name: m['prepare.goal_firmware']() })).toBeDisabled();
  await user.click(screen.getByRole('button', { name: 'Show the plan' }));
  expect(plan).toHaveBeenCalledWith('touran', ['maps'], ['east']);
});

it('saves the Touran with independent NAV and hardware fields', async () => {
  const user = userEvent.setup();
  const canonical = 'MST2_EU_VW_E0220D';
  catalog.info = { version: 'test', origin: 'embedded', check: 'pending', checked_at: null };
  vi.spyOn(commands, 'decodeTrain').mockResolvedValue({
    status: 'ok',
    data: {
      canonical,
      prefix: 'MST2',
      family: 'mib2_standard',
      supplier: 'delphi',
      region: 'EU',
      brand: 'VW',
      suggested_brand: 'volkswagen',
      platform: null,
      build: 'E0220D',
      raw_parts: []
    }
  });
  vi.spyOn(commands, 'checkMuVersion').mockResolvedValue({ status: 'ok', data: 'MU0624' });
  vi.spyOn(commands, 'checkHardwarePartNumber').mockResolvedValue({
    status: 'ok',
    data: '3Q0035846'
  });
  const save = vi
    .spyOn(commands, 'garageCreate')
    .mockResolvedValue({ status: 'ok', data: { ...car, train: canonical } });
  render(CarEditor);
  await user.type(screen.getByRole('textbox', { name: /^Name/ }), 'Touran');
  await user.type(screen.getByRole('textbox', { name: /^Train/ }), canonical);
  await user.type(screen.getByRole('textbox', { name: /^MU version/ }), 'MU0624');
  await user.type(screen.getByRole('textbox', { name: /^Hardware part number/ }), '3Q0035846');
  for (const name of ['Factory navigation', 'Physical NAV button'])
    await user.selectOptions(screen.getByRole('combobox', { name }), 'true');
  await user.click(screen.getByRole('button', { name: 'Save and choose an update' }));
  expect(save).toHaveBeenCalledWith(
    expect.objectContaining({
      name: 'Touran',
      brand: 'volkswagen',
      train: canonical,
      mu_version: 'MU0624',
      hardware_part_number: '3Q0035846',
      hardware_version: null,
      navigation: true,
      nav_button: true
    })
  );
});

it.each(['uk', 'en'] as const)(
  'distinguishes evidence and eligible Touran goals in both modes in %s',
  async (locale) => {
    await i18n.set(locale);
    const touran = {
      ...car,
      id: 'touran',
      train: 'MST2_EU_VW_E0220D',
      mu_version: 'MU0624',
      hardware_part_number: '3Q0035846',
      navigation: true,
      nav_button: true,
      name: 'Touran'
    };
    garage.cars = [touran];
    prepare.expert = false;
    vi.spyOn(commands, 'prepareGoals').mockImplementation(() =>
      Promise.resolve({
        status: 'ok',
        data: {
          delphi: true,
          blocked: null,
          notice: null,
          alpine_firmware_unavailable: false,
          firmware: null,
          newest_listed: null,
          maps_installed: null,
          available: prepare.expert
            ? ['maps', 'logos', 'poi', 'activation']
            : ['maps', 'logos', 'poi'],
          cards: [
            { goal: 'firmware', state: 'unconfirmed', package: null },
            { goal: 'maps', state: 'available', package: null },
            { goal: 'station_database', state: 'need_revision', package: null },
            { goal: 'logos', state: 'available', package: null },
            { goal: 'poi', state: 'available', package: null },
            ...(prepare.expert
              ? [{ goal: 'activation', state: 'available', package: null } as const]
              : [])
          ],
          maps: [],
          route: [],
          candidates: [
            {
              train: 'MST2_EU_VW_P0231D',
              mu: 'MU0633',
              warnings: [],
              digest: null,
              transition: 'reported',
              checksum: false,
              checked: '2026-12-16',
              size: null,
              media: null,
              filesystem: null,
              evidence: [],
              sources: [],
              latest: false,
              conflict: false
            }
          ]
        }
      })
    );
    prepare.forCar(touran.id);
    render(PreparePage);
    expect(await screen.findAllByRole('checkbox')).toHaveLength(5);
    expect(screen.getByRole('checkbox', { name: m['prepare.goal_firmware']() })).toBeDisabled();
    expect(screen.getByRole('checkbox', { name: m['prepare.rsdb']() })).toBeDisabled();
    expect(screen.getByText(m['availability.reported']())).toBeInTheDocument();
    expect(screen.getByText(m['availability.need_revision']())).toBeInTheDocument();
    const user = userEvent.setup();
    await user.click(screen.getByRole('checkbox', { name: m['prepare.goal_poi']() }));
    prepare.expert = true;
    expect(
      await screen.findByRole('checkbox', { name: m['prepare.goal_activation']() })
    ).toBeEnabled();
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
    expect(screen.getByRole('checkbox', { name: m['prepare.goal_poi']() })).toBeChecked();
    prepare.expert = false;
  }
);

it('drops selection and ignores late goal failures after changing vehicles', async () => {
  prepare.chooseCar('one');
  prepare.setGoal('maps', true);
  prepare.mapId = 'region';
  const pending = Promise.withResolvers<Awaited<ReturnType<typeof commands.prepareGoals>>>();
  vi.spyOn(commands, 'prepareGoals').mockReturnValueOnce(pending.promise);
  const load = prepare.loadGoals();
  prepare.chooseCar('two');
  pending.reject(new Error('late'));
  await load;
  expect(prepare.goals).toEqual([]);
  expect(prepare.mapId).toBeNull();
  expect(prepare.goalsBlocked).toBeNull();
});

it.each(['unknown_train', 'no_path', 'conflict', 'series', 'current'] as const)(
  'reflects the exact firmware state %s without offering installation',
  async (state) => {
    vi.spyOn(commands, 'prepareGoals').mockResolvedValue({
      status: 'ok',
      data: {
        available: [],
        cards: [{ goal: 'firmware', state, package: null }],
        route: [],
        candidates: [],
        notice: null,
        maps: [],
        delphi: false,
        blocked: null,
        alpine_firmware_unavailable: false,
        firmware: null,
        newest_listed: null,
        maps_installed: null
      }
    });
    prepare.forCar(car.id);
    render(PreparePage);
    expect(
      await screen.findByRole('checkbox', { name: m['prepare.goal_firmware']() })
    ).toBeDisabled();
    expect(screen.getAllByText(m[`availability.${state}`]()).length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: m['prepare.show_recipe']() })).toBeDisabled();
  }
);

it.each(['en', 'uk'] as const)(
  'requires explicit train and MU and keeps future stages locked in %s',
  async (locale) => {
    await i18n.set(locale);
    const user = userEvent.setup();
    garage.cars = [car];
    prepare.carId = car.id;
    prepare.step = 'steps';
    const route = ['P2104', 'P3260', 'K3343'].map((code, i) => ({
      train: 'MHI2_ER_SKG11_' + code,
      mu: ['MU0318', 'MU0702', 'MU1433'][i] ?? null,
      sources: [],
      checked: null,
      latest: false,
      conflict: false,
      size: null,
      warnings: [],
      digest: null,
      transition: 'documented' as const,
      checksum: false,
      media: null,
      filesystem: 'fat32' as const,
      evidence: []
    }));
    prepare.job = {
      id: 'test-job',
      car_id: car.id,
      train_before: 'MHI2_ER_SKG11_P0260',
      unpacked: null,
      journey: {
        initial_train: 'MHI2_ER_SKG11_P0260',
        initial_mu: 'MU0200',
        route,
        completed: [],
        next: null,
        confirmed: false,
        review: [],
        map_id: null,
        attempts: [],
        failures: [],
        part: null,
        revision: null,
        navigation: null
      },
      goals: ['firmware'],
      expert: false,
      stage: 'steps',
      recipe,
      logo_files: null,
      files: [],
      drives: [],
      steps_done: [],
      created: '',
      updated: '',
      finished: null,
      outcome: null
    };
    vi.spyOn(commands, 'prepareSteps').mockResolvedValue({ status: 'ok', data: [] });
    const submit = vi
      .spyOn(commands, 'prepareInstall')
      .mockResolvedValue({ status: 'error', error: { code: 'installation_mu', params: {} } });
    render(PreparePage);
    expect(screen.getAllByText(new RegExp(m['journey.locked']()))).toHaveLength(2);
    const button = screen.getByRole('button', { name: m['journey.confirm']({ name: car.name }) });
    expect(button).toBeDisabled();
    await user.type(
      screen.getByRole('textbox', { name: m['garage.train']() }),
      'MHI2_ER_SKG11_P2104'
    );
    expect(button).toBeDisabled();
    await user.tab();
    expect(screen.getByRole('textbox', { name: m['garage.mu_version']() })).toHaveFocus();
    await user.keyboard('9999');
    await user.tab();
    expect(button).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(submit).toHaveBeenCalledWith('test-job', car.id, 'MHI2_ER_SKG11_P2104', '9999');
    expect(await screen.findByText(m['error.installation_mu']())).toBeInTheDocument();
    expect(prepare.step).toBe('steps');
  }
);

it('keeps a failed Prepare import off Library and clears it when the job is left', () => {
  vi.spyOn(library, 'load').mockResolvedValue();
  const failed = () => {
    browserImport.view = { ...initialView('K2161.7z', null), phase: 'failed' };
    browserImport.error = new IpcError({
      code: 'firmware_train',
      params: { train, release: target }
    });
  };
  failed();
  browserImport.jobId = 'job-1';
  const page = render(LibraryPage);
  expect(screen.queryByRole('heading', { name: m['library.import_title']() })).toBeNull();
  page.unmount();
  prepare.job = { id: 'job-1' } as JobView;
  prepare.reset();
  expect(browserImport.view).toBeNull();
  expect(browserImport.error).toBeNull();
  failed();
  browserImport.jobId = null;
  render(LibraryPage);
  expect(screen.getByRole('heading', { name: m['library.import_title']() })).toBeVisible();
});

it('stays on Drives after the last card so its capacity result is seen', async () => {
  prepare.job = { id: 'job-1', stage: 'drives' } as JobView;
  prepare.step = 'drives';
  vi.spyOn(commands, 'prepareWriteDrive').mockResolvedValue({
    status: 'ok',
    data: {
      job: { id: 'job-1', stage: 'steps' } as JobView,
      verified: true,
      result: {
        missing: [],
        mismatched: [],
        unexpected: [],
        ejected: true,
        capacity_checked: true,
        capacity_bytes: 124_900_000_000
      }
    }
  });
  const drive = {
    id: 'disk4',
    os_path: '/dev/rdisk4',
    model: 'SD card',
    size: 124_900_000_000,
    vendor: null,
    bus: 'sd' as const,
    label: null,
    mount_points: []
  };
  await prepare.write(0, drive, true);
  expect(prepare.job.stage).toBe('steps');
  expect(prepare.step).toBe('drives');
  expect(prepare.drives[0]?.result?.capacity_checked).toBe(true);
});

it('says why a car cannot be saved instead of disabling Save silently', async () => {
  const user = userEvent.setup();
  vi.spyOn(commands, 'decodeTrain').mockResolvedValue({ status: 'ok', data: audi });
  const save = vi.spyOn(commands, 'garageCreate').mockResolvedValue({ status: 'ok', data: car });
  render(CarEditor);
  await user.type(screen.getByRole('textbox', { name: /^Train/ }), train);
  await user.type(screen.getByRole('textbox', { name: /^Year/ }), '1800');
  expect(await screen.findByText(/Enter a year between/)).toBeInTheDocument();
  const button = await screen.findByRole('button', { name: 'Save and choose an update' });
  await waitFor(() => {
    expect(button).toBeEnabled();
  });
  await user.click(button);
  expect(screen.getByText(m['garage.name_required']())).toBeInTheDocument();
  expect(save).not.toHaveBeenCalled();
});

it('explains why two extras packages need two cards', () => {
  const extras = (index: number, id: string) => ({
    index,
    roles: ['extras' as const],
    label: index === 0 ? 'VFLASH_EXT' : 'VFLASH_EXT2',
    filesystem: 'fat32' as const,
    mode: 'format' as const,
    cluster_size: null,
    packages: [id],
    required_size: 0,
    max_size: null,
    sizes_complete: false,
    writable: true
  });
  const one = render(RecipePanel, { recipe: { ...recipe, drives: [extras(0, 'poi')] } });
  expect(screen.queryByText(m['prepare.drives_own_root']())).toBeNull();
  one.unmount();
  render(RecipePanel, {
    recipe: { ...recipe, drives: [extras(0, 'poi'), extras(1, 'gracenote')] }
  });
  expect(screen.getByText(m['prepare.drives_own_root']())).toBeInTheDocument();
});
