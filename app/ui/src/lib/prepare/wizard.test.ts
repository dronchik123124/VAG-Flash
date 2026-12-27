import { describe, expect, it } from 'vitest';
import type { JobView_Serialize as JobView } from '#lib/ipc/index.ts';
import {
  firstOpenStep,
  hasDeferred,
  keepGoals,
  localized,
  missingFiles,
  moveStep,
  openDrives,
  reached,
  safeLink,
  stepOfStage,
  stepStates,
  toggleGoal,
  totalSize,
  visibleGoals
} from './wizard.ts';

function job(overrides: Partial<JobView> = {}): JobView {
  return {
    unpacked: null,
    journey: null,
    id: 'job',
    logo_files: null,
    car_id: 'car',
    train_before: 'MST2_EU_VW_ZR_P0480T',
    goals: ['toolbox', 'maps'],
    expert: false,
    stage: 'download',
    recipe: {
      packages: [
        {
          id: 'tb',
          kind: 'toolbox',
          name: null,
          version: 'v1',
          reason: 'goal',
          files: [{ name: 'tb.zip', size: 10, checksum: true }],
          role: 'toolbox',
          manual_logos: false,
          release: null,
          checked: null,
          expert_only: false
        },
        {
          id: 'maps',
          kind: 'maps',
          name: null,
          version: '1',
          reason: 'goal',
          files: [{ name: 'maps.7z', size: null, checksum: false }],
          role: 'maps',
          manual_logos: false,
          release: null,
          checked: null,
          expert_only: false
        }
      ],
      drives: [
        {
          index: 0,
          roles: ['toolbox'],
          label: 'VFLASH_TB',
          filesystem: 'fat32',
          mode: 'format',
          cluster_size: null,
          packages: ['tb'],
          required_size: 11,
          max_size: null,
          sizes_complete: true,
          writable: true
        },
        {
          index: 1,
          roles: ['maps'],
          label: null,
          filesystem: 'fat32',
          mode: 'clean',
          cluster_size: 4096,
          packages: ['maps'],
          required_size: 0,
          max_size: null,
          sizes_complete: false,
          writable: true
        }
      ],
      warnings: [],
      target_build: null,
      firmware_path: [],
      firmware_target: null,
      firmware_size: null,
      up_to_date: [],
      procedures: []
    },
    files: [{ package: 'tb', name: 'tb.zip', size: 10, sha256: 'ab', verified: true }],
    drives: [{ index: 0, label: 'VFLASH_TB', size: 100, manual: false, verified: true, at: 'x' }],
    steps_done: [],
    created: 'x',
    updated: 'x',
    finished: null,
    outcome: null,
    ...overrides
  };
}

describe('goals', () => {
  it('show region conversion only in expert mode', () => {
    expect(visibleGoals(false)).not.toContain('region_conversion');
    expect(visibleGoals(true)).toContain('region_conversion');
  });

  it('drop expert goals when expert mode goes off', () => {
    expect(keepGoals(['maps', 'region_conversion'], false)).toEqual(['maps']);
  });

  it('keep a stable order whatever the click order', () => {
    let goals = toggleGoal([], 'maps', true);
    goals = toggleGoal(goals, 'firmware', true);
    expect(goals).toEqual(['firmware', 'maps']);
    expect(toggleGoal(goals, 'firmware', false)).toEqual(['maps']);
  });
});

describe('stages', () => {
  it('map job stages to wizard steps', () => {
    expect(stepOfStage('download')).toBe('download');
    expect(stepOfStage('done')).toBe('steps');
  });

  it('only reach stages the job has got to', () => {
    expect(reached(job(), 'download')).toBe(true);
    expect(reached(job(), 'drives')).toBe(false);
    expect(reached(job({ stage: 'done' }), 'steps')).toBe(true);
    expect(reached(job(), 'recipe')).toBe(true);
  });

  it('mark earlier steps done', () => {
    expect(stepStates('recipe')).toEqual([
      'done',
      'done',
      'current',
      'upcoming',
      'upcoming',
      'upcoming'
    ]);
  });

  it('list what is still to do', () => {
    expect(openDrives(job())).toEqual([1]);
    expect(missingFiles(job())).toEqual([{ package: 'maps', file: 'maps.7z' }]);
  });
});

describe('steps', () => {
  it('move with arrow keys inside the list', () => {
    expect(moveStep(0, 3, 'ArrowRight')).toBe(1);
    expect(moveStep(0, 3, 'ArrowLeft')).toBe(0);
    expect(moveStep(2, 3, 'ArrowRight')).toBe(2);
    // Up and down scroll the page.
    expect(moveStep(2, 3, 'ArrowUp')).toBe(2);
    expect(moveStep(1, 3, 'Enter')).toBe(1);
    expect(moveStep(0, 0, 'ArrowRight')).toBe(0);
  });

  it('open at the first step not ticked', () => {
    expect(firstOpenStep(['a', 'b', 'c'], ['a'])).toBe(1);
    expect(firstOpenStep(['a', 'b'], ['a', 'b'])).toBe(1);
    expect(firstOpenStep([], [])).toBe(0);
  });
});

describe('helpers', () => {
  it('pick the text for the language', () => {
    expect(localized({ en: 'Hi', uk: 'Привіт' }, 'uk')).toBe('Привіт');
    expect(localized(null, 'en')).toBe('');
  });

  it('open only web links', () => {
    expect(safeLink('https://example.org/a')).toBe(true);
    expect(safeLink('javascript:alert(1)')).toBe(false);
    expect(safeLink('file:///etc/passwd')).toBe(false);
  });

  it('keep goals put aside behind the last firmware stage, also after a restart', () => {
    const journey = {
      initial_train: 'MST2_EU_VW_ZR_P0478T',
      initial_mu: null,
      route: [],
      completed: ['first'],
      next: null,
      confirmed: true,
      review: ['maps' as const],
      map_id: 'mst2_maps_eu_as_2710',
      attempts: [],
      failures: [],
      part: null,
      revision: null,
      navigation: null
    };
    expect(hasDeferred(job({ outcome: 'success', journey }))).toBe(true);
    expect(hasDeferred(job({ outcome: 'success', journey: { ...journey, next: 'child' } }))).toBe(
      false
    );
    expect(hasDeferred(job({ outcome: 'success', journey: { ...journey, review: [] } }))).toBe(
      false
    );
    expect(hasDeferred(job({ outcome: 'failed', journey }))).toBe(false);
    expect(hasDeferred(job({ outcome: 'success' }))).toBe(false);
  });

  it('add sizes and note missing ones', () => {
    expect(totalSize([1, 2])).toEqual({ bytes: 3, complete: true });
    expect(totalSize([1, null])).toEqual({ bytes: 1, complete: false });
  });
});
