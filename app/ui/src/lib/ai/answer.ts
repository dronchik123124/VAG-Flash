/**
 * Answers arrive as text with a little Markdown: paragraphs, lists, bold,
 * inline code and links. Only links to pages the app's own tools returned are
 * clickable; any other address is shown as its words, so an answer can never
 * send the user somewhere the app does not know.
 */

export type Segment =
  { kind: 'text' | 'strong' | 'code'; text: string } | { kind: 'link'; text: string; url: string };

export type Block =
  | { kind: 'paragraph'; segments: Segment[] }
  | { kind: 'list'; ordered: boolean; start: number; items: Segment[][] };

const INLINE = /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|\*\*([^*\n]+)\*\*|`([^`\n]+)`/g;
const BULLET = /^\s*[-*•]\s+(.*)$/;
const NUMBER = /^\s*(\d{1,3})[.)]\s+(.*)$/;

export function parseInline(text: string, allowed: ReadonlySet<string>): Segment[] {
  const segments: Segment[] = [];
  let last = 0;
  const plain = (value: string) => {
    if (value !== '') segments.push({ kind: 'text', text: value });
  };
  for (const match of text.matchAll(INLINE)) {
    const [whole, label, url, strong, code] = match;
    plain(text.slice(last, match.index));
    if (label !== undefined && url !== undefined) {
      if (allowed.has(url)) segments.push({ kind: 'link', text: label, url });
      else plain(label);
    } else if (strong !== undefined) segments.push({ kind: 'strong', text: strong });
    else if (code !== undefined) segments.push({ kind: 'code', text: code });
    last = match.index + whole.length;
  }
  plain(text.slice(last));
  return segments;
}

export function parseAnswer(answer: string, allowed: readonly string[]): Block[] {
  const links = new Set(allowed);
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const flush = () => {
    const text = paragraph.join('\n').trim();
    paragraph = [];
    if (text !== '') blocks.push({ kind: 'paragraph', segments: parseInline(text, links) });
  };
  for (const line of answer.split('\n')) {
    const bullet = BULLET.exec(line);
    const number = NUMBER.exec(line);
    if (!bullet && !number) {
      if (line.trim() === '') flush();
      // The model was asked for no headings; one that slips through is a line of text.
      else paragraph.push(line.replace(/^#{1,6}\s+/, ''));
      continue;
    }
    flush();
    const ordered = number !== null;
    const text = (number?.[2] ?? bullet?.[1] ?? '').trim();
    const open = blocks.at(-1);
    if (open?.kind === 'list' && open.ordered === ordered) {
      open.items.push(parseInline(text, links));
    } else {
      blocks.push({
        kind: 'list',
        ordered,
        start: Number(number?.[1] ?? 1),
        items: [parseInline(text, links)]
      });
    }
  }
  flush();
  return blocks;
}
