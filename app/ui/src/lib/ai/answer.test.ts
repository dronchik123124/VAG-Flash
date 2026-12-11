import { describe, expect, it } from 'vitest';
import { parseAnswer } from './answer.ts';

const allowed = ['https://github.com/a/wiki', 'https://driver.top/exp/470587/'];

describe('parseAnswer', () => {
  it('turns allowed Markdown links into link segments', () => {
    const [p] = parseAnswer('Use SD1 [M.I.B. wiki](https://github.com/a/wiki).', allowed);
    expect(p?.cited).toBe(true);
    expect(p?.segments).toEqual([
      { kind: 'text', text: 'Use SD1 ' },
      { kind: 'link', text: 'M.I.B. wiki', url: 'https://github.com/a/wiki' },
      { kind: 'text', text: '.' }
    ]);
  });

  it('keeps only the words of links that were not in the context', () => {
    const [p] = parseAnswer('See [this](https://evil.example/x).', allowed);
    expect(p?.cited).toBe(false);
    expect(p?.segments).toEqual([
      { kind: 'text', text: 'See ' },
      { kind: 'text', text: 'this' },
      { kind: 'text', text: '.' }
    ]);
  });

  it('marks each paragraph separately', () => {
    const paragraphs = parseAnswer(
      'First [s](https://driver.top/exp/470587/)\n\n  \n\nSecond without a source',
      allowed
    );
    expect(paragraphs.map((p) => p.cited)).toEqual([true, false]);
  });

  it('never makes javascript or relative URLs clickable', () => {
    const [p] = parseAnswer('[x](javascript:alert(1)) [y](/settings)', allowed);
    expect(p?.segments.every((s) => s.kind === 'text')).toBe(true);
  });
});
