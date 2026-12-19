import type {
  Brand,
  CarInput_Deserialize as CarInput,
  Car_Serialize as Car
} from '#lib/ipc/index.ts';

export const BRANDS: readonly Brand[] = ['volkswagen', 'skoda', 'seat', 'cupra', 'audi'];

/** Must match MIN_YEAR and MAX_YEAR in app/src-tauri/src/garage.rs. */
export const MIN_YEAR = 1990;
export const MAX_YEAR = 2100;

/** What the inputs hold: plain strings, `''` for an unset brand. */
export interface CarForm {
  name: string;
  brand: Brand | '';
  model: string;
  year: string;
  train: string;
  muVersion: string;
  hardwarePartNumber: string;
  hardwareVersion: string;
  navigation: string;
  navButton: string;
  versions: Record<string, string>;
  notes: string;
}

export type LocalError = 'name_required' | 'year_invalid';

export interface LocalErrors {
  name?: LocalError;
  year?: LocalError;
}

/** Result of the Rust-side checks for the identifier fields. */
export interface RemoteChecks {
  train: 'empty' | 'pending' | 'valid' | 'invalid';
  muVersion: 'empty' | 'pending' | 'valid' | 'invalid';
  hardwarePartNumber: 'empty' | 'pending' | 'valid' | 'invalid';
}

export function emptyForm(): CarForm {
  return {
    name: '',
    brand: '',
    model: '',
    year: '',
    train: '',
    muVersion: '',
    hardwarePartNumber: '',
    hardwareVersion: '',
    navigation: '',
    navButton: '',
    versions: {},
    notes: ''
  };
}

export function fromCar(car: Car): CarForm {
  return {
    name: car.name,
    brand: car.brand ?? '',
    model: car.model ?? '',
    year: car.year === null ? '' : String(car.year),
    train: car.train,
    muVersion: car.mu_version ?? '',
    hardwarePartNumber: car.hardware_part_number ?? '',
    hardwareVersion: car.hardware_version ?? '',
    navigation: String(car.navigation ?? ''),
    navButton: String(car.nav_button ?? ''),
    versions: { ...car.component_versions },
    notes: car.notes
  };
}

function parseYear(value: string): number | null | undefined {
  const trimmed = value.trim();
  if (trimmed === '') return null;
  if (!/^\d{4}$/.test(trimmed)) return undefined;
  const year = Number(trimmed);
  return year >= MIN_YEAR && year <= MAX_YEAR ? year : undefined;
}

export function localErrors(form: CarForm): LocalErrors {
  const errors: LocalErrors = {};
  if (form.name.trim() === '') errors.name = 'name_required';
  if (parseYear(form.year) === undefined) errors.year = 'year_invalid';
  return errors;
}

const blankToNull = (value: string) => (value.trim() === '' ? null : value.trim());

export function toInput(form: CarForm): CarInput {
  return {
    name: form.name.trim(),
    brand: form.brand === '' ? null : form.brand,
    model: blankToNull(form.model),
    year: parseYear(form.year) ?? null,
    train: form.train.trim(),
    mu_version: blankToNull(form.muVersion),
    hardware_part_number: blankToNull(form.hardwarePartNumber),
    hardware_version: blankToNull(form.hardwareVersion),
    navigation: form.navigation === '' ? null : form.navigation === 'true',
    nav_button: form.navButton === '' ? null : form.navButton === 'true',
    component_versions: { ...form.versions },
    notes: form.notes.trim()
  };
}

/** The train is required; the optional identifiers only block saving when filled in and wrong. */
/**
 * The backend checks have passed. Save stays clickable while only the name
 * or year is wrong, so pressing it can say what is missing.
 */
export function checksPassed(checks: RemoteChecks): boolean {
  if (checks.train !== 'valid') return false;
  return (
    (checks.muVersion === 'empty' || checks.muVersion === 'valid') &&
    (checks.hardwarePartNumber === 'empty' || checks.hardwarePartNumber === 'valid')
  );
}

export function canSave(form: CarForm, checks: RemoteChecks): boolean {
  const errors = localErrors(form);
  if (errors.name || errors.year) return false;
  return checksPassed(checks);
}
