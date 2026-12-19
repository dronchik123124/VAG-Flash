import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { contrastRatio, parseTokens, resolveToken, type Scheme } from './tokens';

const tokens = parseTokens(readFileSync(new URL('./tokens.css', import.meta.url), 'utf8'));

describe('token contrast meets WCAG AA', () => {
  const schemes: Scheme[] = ['light', 'dark'];
  const texts = ['--color-text', '--color-text-muted'];
  const backgrounds = ['--color-bg', '--color-bg-subtle'];

  for (const scheme of schemes) {
    for (const text of texts) {
      for (const bg of backgrounds) {
        it(`${text} on ${bg} (${scheme})`, () => {
          const ratio = contrastRatio(
            resolveToken(tokens, text, scheme),
            resolveToken(tokens, bg, scheme)
          );
          expect(ratio).toBeGreaterThanOrEqual(4.5);
        });
      }
    }
  }
});

describe('keyboard focus and labels on tinted backgrounds', () => {
  for (const scheme of ['light', 'dark'] as const) {
    const color = (name: string) => resolveToken(tokens, '--color-' + name, scheme);
    for (const tone of ['accent', 'success', 'warning', 'danger']) {
      it(`${tone} badge meets AA (${scheme})`, () => {
        const foreground = tone === 'danger' ? 'danger-text' : tone + '-on-subtle';
        expect(contrastRatio(color(foreground), color(tone + '-subtle'))).toBeGreaterThanOrEqual(
          4.5
        );
      });
    }
    it(`focus ring contrasts with the page and sidebar (${scheme})`, () => {
      for (const bg of ['bg', 'bg-subtle', 'element']) {
        expect(contrastRatio(color('focus'), color(bg))).toBeGreaterThanOrEqual(3);
      }
    });
  }
});

describe('text on solid fills meets WCAG AA', () => {
  const pairs: [string, string][] = [
    ['--color-on-accent', '--color-accent-solid'],
    ['--color-on-accent', '--color-accent-solid-hover'],
    ['--color-on-success', '--color-success-solid'],
    ['--color-on-success', '--color-success-solid-hover'],
    ['--color-on-danger', '--color-danger-solid'],
    ['--color-on-danger', '--color-danger-solid-hover'],
    ['--color-on-warning', '--color-warning'],
    ['--color-on-warning', '--color-warning-hover']
  ];
  for (const scheme of ['light', 'dark'] as const) {
    for (const [text, bg] of pairs) {
      it(`${text} on ${bg} (${scheme})`, () => {
        const ratio = contrastRatio(
          resolveToken(tokens, text, scheme),
          resolveToken(tokens, bg, scheme)
        );
        expect(ratio).toBeGreaterThanOrEqual(4.5);
      });
    }
  }
});

describe('token parsing', () => {
  it('resolves both sides of light-dark through var()', () => {
    expect(resolveToken(tokens, '--color-bg', 'light')).toBe('#fcfcfd');
    expect(resolveToken(tokens, '--color-bg', 'dark')).toBe('#111113');
  });

  it('computes known contrast ratios', () => {
    expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 5);
    expect(contrastRatio('#777777', '#777777')).toBeCloseTo(1, 5);
  });
});
