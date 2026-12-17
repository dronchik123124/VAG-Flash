import { describe, expect, it } from 'vitest';
import en from '../../../messages/en.json';
import uk from '../../../messages/uk.json';
import type { GoalState } from '#lib/ipc/index.ts';

// A record, so a new state the UI does not explain fails the type check.
const all: Record<GoalState, true> = {
  available: true,
  update: true,
  current: true,
  need_mu: true,
  need_part: true,
  need_revision: true,
  need_navigation: true,
  no_navigation: true,
  need_build: true,
  prerequisite: true,
  no_package: true,
  incompatible: true,
  conflict: true,
  unknown_train: true,
  no_path: true,
  series: true,
  unconfirmed: true
};
const states = Object.keys(all);

describe('goal reasons', () => {
  it('explain every state in both languages', () => {
    for (const messages of [en, uk]) {
      const texts = messages.availability as Record<string, string>;
      for (const state of states) expect(texts[state], state).toBeTruthy();
    }
  });

  it('tell missing navigation apart from none', () => {
    for (const messages of [en, uk]) {
      const texts = messages.availability as Record<string, string>;
      expect(texts.no_navigation).not.toBe(texts.need_navigation);
    }
    expect(en.availability.no_navigation).not.toMatch(/Garage/);
  });
});
