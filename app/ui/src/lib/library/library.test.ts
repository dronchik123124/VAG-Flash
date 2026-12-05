import { describe, expect, it } from 'vitest';
import {
  outcomeMessage,
  progressValue,
  summary,
  toRows,
  type LibraryInfo,
  type LibraryPackage
} from './library.ts';

// 2026-12-05T12:00:00Z
const NOON = 1_796_472_000;

function pkg(overrides: Partial<LibraryPackage>): LibraryPackage {
  return {
    id: 'pkg',
    name: { en: 'Package', uk: 'Пакет' },
    kind: 'maps',
    version: '1.0',
    size: 1_500_000_000,
    files: [],
    missing: [],
    verification: 'unverified',
    verified_at: null,
    added: NOON,
    last_used: NOON,
    ...overrides
  };
}

function info(packages: LibraryPackage[], free: number | null = 50_000_000_000): LibraryInfo {
  return { packages, path: '/cache', used: 2_000_000_000, free };
}

describe('library view model', () => {
  it('sorts by kind, then by name, with dropped packages last', () => {
    const rows = toRows(
      info([
        pkg({ id: 'retired', name: null, kind: null, version: null }),
        pkg({ id: 'maps_b', name: { en: 'Maps 10', uk: 'Карти 10' } }),
        pkg({ id: 'maps_a', name: { en: 'Maps 9', uk: 'Карти 9' } }),
        pkg({ id: 'tb', kind: 'toolbox', name: { en: 'Toolbox', uk: 'Toolbox' } }),
        pkg({ id: 'fw', kind: 'firmware', name: { en: 'Firmware', uk: 'Прошивка' } })
      ]),
      'en'
    );
    expect(rows.map((r) => r.id)).toEqual(['fw', 'tb', 'maps_a', 'maps_b', 'retired']);
    const retired = rows[4];
    expect(retired).toMatchObject({ name: 'retired', retired: true, kind: '', version: '' });
  });

  it('uses the catalog name in the UI language', () => {
    const [row] = toRows(info([pkg({})]), 'uk');
    expect(row?.name).toBe('Пакет');
  });

  it('maps verification states to labels and tones', () => {
    const rows = toRows(
      info([
        pkg({ id: 'a', verification: 'catalog', verified_at: NOON }),
        pkg({ id: 'b', verification: 'metainfo', verified_at: NOON }),
        pkg({ id: 'c', verification: 'unverified' }),
        pkg({ id: 'd', verification: 'failed', verified_at: NOON })
      ]),
      'en'
    );
    const byId = Object.fromEntries(rows.map((r) => [r.id, r]));
    expect(byId.a).toMatchObject({ stateLabel: 'Verified by catalog', stateTone: 'success' });
    expect(byId.b).toMatchObject({
      stateLabel: 'Verified by metainfo2.txt',
      stateTone: 'success'
    });
    expect(byId.c).toMatchObject({
      stateLabel: 'Unverified source',
      stateTone: 'warning',
      checkedAt: null
    });
    expect(byId.d).toMatchObject({ stateLabel: 'Check failed', stateTone: 'danger' });
    expect(byId.a?.checkedAt).toContain('2026');
  });

  it('formats sizes and keeps missing files', () => {
    const [row] = toRows(info([pkg({ missing: ['maps.7z.003'] })]), 'en');
    expect(row?.size).toBe('1.5 GB');
    expect(row?.bytes).toBe(1_500_000_000);
    expect(row?.missing).toEqual(['maps.7z.003']);
    expect(row?.lastUsed).toContain('2026');
  });

  it('sums up the cache', () => {
    expect(summary(info([pkg({}), pkg({ id: 'b' })]), 'en')).toEqual({
      count: 2,
      total: '2 GB',
      free: '50 GB'
    });
    expect(summary(info([], null), 'en').free).toBe('Unknown');
  });

  it('turns check results into messages', () => {
    expect(outcomeMessage({ kind: 'catalog' }, 'Maps')).toEqual({
      tone: 'success',
      title: 'Maps matches the checksums in the catalog.',
      files: []
    });
    expect(outcomeMessage({ kind: 'metainfo', release: 'X' }, 'FW').tone).toBe('success');
    expect(outcomeMessage({ kind: 'unverified' }, 'Maps').tone).toBe('warning');
    expect(outcomeMessage({ kind: 'damaged', file: 'a.zip' }, 'Maps')).toMatchObject({
      tone: 'danger',
      title: expect.stringContaining('a.zip') as string
    });
    expect(outcomeMessage({ kind: 'catalog_mismatch', file: 'b.zip' }, 'Maps').tone).toBe('danger');
    const mismatch = outcomeMessage(
      { kind: 'metainfo_mismatch', files: ['Unit/app.bin'], count: 12 },
      'FW'
    );
    expect(mismatch.tone).toBe('danger');
    expect(mismatch.title).toContain('12');
    expect(mismatch.files).toEqual(['Unit/app.bin']);
  });

  it('shows an indeterminate bar until the total is known', () => {
    expect(progressValue(null)).toBeUndefined();
    expect(progressValue({ stage: 'extracting', done: 0, total: 0 })).toBeUndefined();
    expect(progressValue({ stage: 'hashing', done: 5, total: 10 })).toBe(5);
  });
});
