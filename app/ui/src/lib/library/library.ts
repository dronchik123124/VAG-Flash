import { formatBytes } from '#lib/drives/bytes.ts';
import type {
  LibraryInfo_Serialize as LibraryInfo,
  LibraryPackage_Serialize as LibraryPackage,
  Locale,
  OutcomeView_Serialize as OutcomeView,
  PackageKind,
  VerificationView,
  VerifyProgress,
  VerifyStage
} from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';

export type { LibraryInfo, LibraryPackage, OutcomeView, VerifyProgress };

export type Tone = 'neutral' | 'success' | 'warning' | 'danger';

export interface LibraryRow {
  id: string;
  name: string;
  /** The catalog no longer lists this package. */
  retired: boolean;
  kind: string;
  version: string;
  size: string;
  bytes: number;
  state: VerificationView;
  stateLabel: string;
  stateTone: Tone;
  checkedAt: string | null;
  lastUsed: string;
  missing: string[];
}

export interface Summary {
  count: number;
  total: string;
  free: string;
}

export interface OutcomeMessage {
  tone: 'success' | 'warning' | 'danger';
  title: string;
  files: string[];
}

// Firmware first: it is what the rest of a recipe depends on.
const KIND_ORDER: PackageKind[] = [
  'firmware',
  'toolbox',
  'activation',
  'maps',
  'poi',
  'logos',
  'station_database',
  'gracenote'
];

export function kindLabel(kind: PackageKind | null): string {
  switch (kind) {
    case 'firmware':
      return m['library.kind_firmware']();
    case 'toolbox':
      return m['library.kind_toolbox']();
    case 'maps':
      return m['library.kind_maps']();
    case 'poi':
      return m['library.kind_poi']();
    case 'station_database':
      return m['prepare.rsdb']();
    case 'logos':
      return m['library.kind_logos']();
    case 'gracenote':
      return m['library.kind_gracenote']();
    case 'activation':
      return m['library.kind_activation']();
    case null:
      return '';
  }
}

export function stateLabel(state: VerificationView): string {
  switch (state) {
    case 'catalog':
      return m['library.state_catalog']();
    case 'metainfo':
      return m['library.state_metainfo']();
    case 'unverified':
      return m['library.state_unverified']();
    case 'failed':
      return m['library.state_failed']();
  }
}

export function stateTone(state: VerificationView): Tone {
  switch (state) {
    case 'catalog':
    case 'metainfo':
      return 'success';
    case 'unverified':
      return 'warning';
    case 'failed':
      return 'danger';
  }
}

export function stageLabel(stage: VerifyStage): string {
  switch (stage) {
    case 'hashing':
      return m['library.stage_hashing']();
    case 'extracting':
      return m['library.stage_extracting']();
    case 'checking':
      return m['library.stage_checking']();
  }
}

export function packageName(pkg: LibraryPackage, locale: Locale): string {
  if (!pkg.name) return pkg.id;
  return locale === 'uk' ? pkg.name.uk : pkg.name.en;
}

function formatDate(unixSeconds: number, locale: Locale): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium' }).format(
    new Date(unixSeconds * 1000)
  );
}

function kindRank(kind: PackageKind | null): number {
  return kind === null ? KIND_ORDER.length : KIND_ORDER.indexOf(kind);
}

/** Rows sorted by kind, then by name; packages the catalog dropped go last. */
export function toRows(info: LibraryInfo, locale: Locale): LibraryRow[] {
  const collator = new Intl.Collator(locale, { numeric: true });
  return [...info.packages]
    .sort(
      (a, b) =>
        kindRank(a.kind) - kindRank(b.kind) ||
        collator.compare(packageName(a, locale), packageName(b, locale))
    )
    .map((pkg) => ({
      id: pkg.id,
      name: packageName(pkg, locale),
      retired: pkg.name === null,
      kind: kindLabel(pkg.kind),
      version: pkg.version ?? '',
      size: formatBytes(pkg.size, locale),
      bytes: pkg.size,
      state: pkg.verification,
      stateLabel: stateLabel(pkg.verification),
      stateTone: stateTone(pkg.verification),
      checkedAt: pkg.verified_at === null ? null : formatDate(pkg.verified_at, locale),
      lastUsed: formatDate(pkg.last_used, locale),
      missing: pkg.missing
    }));
}

export function summary(info: LibraryInfo, locale: Locale): Summary {
  return {
    count: info.packages.length,
    total: formatBytes(info.used, locale),
    free: info.free === null ? m['library.free_unknown']() : formatBytes(info.free, locale)
  };
}

export function outcomeMessage(outcome: OutcomeView, name: string): OutcomeMessage {
  switch (outcome.kind) {
    case 'catalog':
      return { tone: 'success', title: m['library.outcome_catalog']({ name }), files: [] };
    case 'metainfo':
      return { tone: 'success', title: m['library.outcome_metainfo']({ name }), files: [] };
    case 'unverified':
      return { tone: 'warning', title: m['library.outcome_unverified']({ name }), files: [] };
    case 'damaged':
      return {
        tone: 'danger',
        title: m['library.outcome_damaged']({ file: outcome.file }),
        files: []
      };
    case 'catalog_mismatch':
      return {
        tone: 'danger',
        title: m['library.outcome_catalog_mismatch']({ file: outcome.file }),
        files: []
      };
    case 'metainfo_mismatch':
      return {
        tone: 'danger',
        title: m['library.outcome_metainfo_mismatch']({ name, count: String(outcome.count) }),
        files: outcome.files
      };
  }
}

/** Undefined while the total is unknown, so the bar shows as indeterminate. */
export function progressValue(progress: VerifyProgress | null): number | undefined {
  if (!progress || progress.total === 0) return undefined;
  return Math.min(progress.done, progress.total);
}
