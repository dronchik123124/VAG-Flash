import { it, expect } from 'vitest';
import type { Procedure_Serialize as Guide } from '#lib/ipc/index.ts';
import { guideSteps } from './guides.ts';
function guide(id: string): Guide {
  const title = { en: 'Example', uk: 'Приклад' };
  return {
    id,
    title,
    applies_to: {},
    sources: [{ url: 'https://example.org/' }],
    checked: '2026-12-15',
    steps: [
      { id: 'base', text: title, type: 'check', sources: [] },
      { id: 'expert', text: title, type: 'check', sources: [], when: { expert: true } },
      { id: 'other', text: title, type: 'check', sources: [], when: { families: ['other'] } }
    ]
  };
}
it('resolves shared sections, conditions, sources and localized labels offline', () => {
  const p = guide('main');
  const recovery = guide('recovery');
  p.if_it_fails = { procedure: recovery.id };
  const steps = guideSteps([p, recovery], p, 'family', 'uk', false);
  expect(steps.map((s) => s.key)).toEqual(['main/steps/base', 'recovery/if_it_fails/base']);
  expect(steps[0]?.sources).toEqual(['https://example.org/']);
  expect(steps[0]?.text).toBe('Приклад');
  expect(guideSteps([p], p, 'family', 'en', true).map((s) => s.id)).toEqual(['base', 'expert']);
});

it('labels the steps of each family while the unit is unknown', () => {
  const p = guide('main');
  const steps = guideSteps([p], p, '', 'en', false, undefined, (id) => id.toUpperCase());
  expect(steps.map((s) => s.text)).toEqual(['Example', 'OTHER · Example']);
});

it('leaves out steps for other units once the car is known', () => {
  const p = guide('main');
  const text = p.title;
  p.steps.push(
    { id: 'delphi', text, type: 'check', sources: [], when: { trains: ['MST2_*_?????D'] } },
    { id: 'technisat', text, type: 'check', sources: [], when: { trains: ['MST2_*T'] } }
  );
  const ids = (train?: string) => guideSteps([p], p, 'family', 'en', false, train).map((s) => s.id);
  expect(ids()).toEqual(['base', 'delphi', 'technisat']);
  expect(ids('MST2_EU_VW_E0220D')).toEqual(['base', 'delphi']);
  expect(guideSteps([p], p, 'family', 'en', false, 'MST2_EU_VW_E0220D')[1]?.text).toBe('Example');
});
