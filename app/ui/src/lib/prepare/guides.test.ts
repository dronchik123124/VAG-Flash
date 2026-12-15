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
