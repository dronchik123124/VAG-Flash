/**
 * Answers arrive as plain text with Markdown links. Only links to URLs the
 * app sent as context are made clickable; a paragraph without one is marked
 * as having no source (PLAN §5.9: every claim carries a link).
 */

export type Segment = { kind: 'text'; text: string } | { kind: 'link'; text: string; url: string };

export interface Paragraph {
  segments: Segment[];
  cited: boolean;
}

const LINK = /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)/g;

export function parseAnswer(answer: string, allowed: readonly string[]): Paragraph[] {
  const links = new Set(allowed);
  return answer
    .split(/\n\s*\n/)
    .map((p) => p.trim())
    .filter((p) => p !== '')
    .map((text) => {
      const segments: Segment[] = [];
      let last = 0;
      let cited = false;
      for (const match of text.matchAll(LINK)) {
        const [whole, label = '', url = ''] = match;
        const start = match.index;
        if (start > last) segments.push({ kind: 'text', text: text.slice(last, start) });
        if (links.has(url)) {
          segments.push({ kind: 'link', text: label, url });
          cited = true;
        } else {
          // A link the context did not contain is shown as its words only.
          segments.push({ kind: 'text', text: label });
        }
        last = start + whole.length;
      }
      if (last < text.length) segments.push({ kind: 'text', text: text.slice(last) });
      return { segments, cited };
    });
}
