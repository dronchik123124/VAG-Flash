import { describe, expect, it } from 'vitest';
import { canSave, emptyForm, fromCar, localErrors, toInput, type RemoteChecks } from './carForm.ts';

const valid: RemoteChecks = { train: 'valid', muVersion: 'empty', hardwarePartNumber: 'empty' };

describe('car form', () => {
  it('requires a name and a valid train', () => {
    const form = { ...emptyForm(), train: 'MHI2_ER_VWG11_P3301' };
    expect(localErrors(form)).toEqual({ name: 'name_required' });
    expect(canSave(form, valid)).toBe(false);
    form.name = 'Golf';
    expect(canSave(form, valid)).toBe(true);
    expect(canSave(form, { ...valid, train: 'invalid' })).toBe(false);
    expect(canSave(form, { ...valid, train: 'pending' })).toBe(false);
    expect(canSave(form, { ...valid, train: 'empty' })).toBe(false);
  });

  it('accepts an empty year and rejects nonsense', () => {
    const form = { ...emptyForm(), name: 'Golf' };
    expect(localErrors(form)).toEqual({});
    for (const year of ['20', '1989', '2101', 'abcd', '2017.5']) {
      expect(localErrors({ ...form, year }).year, year).toBe('year_invalid');
    }
    expect(localErrors({ ...form, year: ' 2017 ' })).toEqual({});
  });

  it('blocks saving only on filled-in wrong identifiers', () => {
    const form = { ...emptyForm(), name: 'Golf' };
    expect(canSave(form, { ...valid, muVersion: 'invalid' })).toBe(false);
    expect(canSave(form, { ...valid, hardwarePartNumber: 'invalid' })).toBe(false);
    expect(canSave(form, { ...valid, muVersion: 'pending' })).toBe(false);
    expect(canSave(form, { ...valid, muVersion: 'valid', hardwarePartNumber: 'valid' })).toBe(true);
  });

  it('turns the form into a trimmed command input', () => {
    expect(
      toInput({
        ...emptyForm(),
        name: ' Golf ',
        brand: '',
        model: '  ',
        year: '2017',
        train: ' MHI2_ER_VWG11_P3301 ',
        muVersion: '',
        hardwarePartNumber: ' 3Q0035846A ',
        notes: ' note '
      })
    ).toEqual({
      name: 'Golf',
      brand: null,
      model: null,
      year: 2017,
      train: 'MHI2_ER_VWG11_P3301',
      mu_version: null,
      hardware_version: null,
      navigation: null,
      nav_button: null,
      component_versions: {},
      hardware_part_number: '3Q0035846A',
      notes: 'note'
    });
  });

  it('round-trips a saved car', () => {
    const form = fromCar({
      id: 'id',
      name: 'Octavia',
      brand: 'skoda',
      model: null,
      year: null,
      train: 'MST2_EU_SK_ZR_P0478T',
      mu_version: 'MU0478',
      hardware_version: null,
      navigation: null,
      nav_button: null,
      component_versions: {},
      hardware_part_number: null,
      notes: '',
      created: '2026-11-30T10:00:00Z',
      updated: '2026-11-30T10:00:00Z'
    });
    expect(form.brand).toBe('skoda');
    expect(form.year).toBe('');
    expect(toInput(form)).toMatchObject({ brand: 'skoda', year: null, mu_version: 'MU0478' });
  });
});

it('keeps the Delphi part, revision and navigation independent', () => {
  const form = {
    ...emptyForm(),
    name: 'Touran',
    train: 'MST2_EU_VW_E0220D',
    hardwarePartNumber: '3Q0035846',
    muVersion: 'MU0624',
    navButton: 'true'
  };
  expect(toInput(form)).toMatchObject({
    hardware_part_number: '3Q0035846',
    hardware_version: null,
    mu_version: 'MU0624',
    navigation: null,
    nav_button: true
  });
  expect(toInput({ ...form, navigation: 'false', hardwareVersion: '820' })).toMatchObject({
    navigation: false,
    hardware_version: '820'
  });
});
