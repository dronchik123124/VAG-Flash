import { describe, expect, it } from 'vitest';
import { parseAnswer } from './answer.ts';

const GUIDE = 'https://example.org/guide';

describe('parseAnswer', () => {
  it('links only to pages the tools returned', () => {
    const [known, unknown] = parseAnswer(
      `See [the guide](${GUIDE}).\n\nOr [this](https://evil.example/x).`,
      [GUIDE]
    );
    expect(known).toEqual({
      kind: 'paragraph',
      segments: [
        { kind: 'text', text: 'See ' },
        { kind: 'link', text: 'the guide', url: GUIDE },
        { kind: 'text', text: '.' }
      ]
    });
    expect(JSON.stringify(unknown)).not.toContain('evil.example');
    expect(JSON.stringify(unknown)).toContain('this');
  });

  it('keeps lists together across blank lines and splits kinds', () => {
    const blocks = parseAnswer('Кроки:\n1. Один\n\n2. **Два**\n- a\n- `b`\nКінець', []);
    expect(blocks.map((b) => b.kind)).toEqual(['paragraph', 'list', 'list', 'paragraph']);
    const [, ordered, bullets] = blocks;
    expect(ordered).toMatchObject({ ordered: true, start: 1 });
    expect(ordered?.kind === 'list' && ordered.items[1]).toEqual([{ kind: 'strong', text: 'Два' }]);
    expect(bullets?.kind === 'list' && bullets.items[1]).toEqual([{ kind: 'code', text: 'b' }]);
  });

  it('numbers a list that continues after text', () => {
    const blocks = parseAnswer('1. a\n\ntext\n\n2. b', []);
    expect(blocks[2]).toMatchObject({ kind: 'list', start: 2 });
  });

  it('shows half-streamed markup as text', () => {
    expect(parseAnswer('**Поча', [])).toEqual([
      { kind: 'paragraph', segments: [{ kind: 'text', text: '**Поча' }] }
    ]);
  });
});
