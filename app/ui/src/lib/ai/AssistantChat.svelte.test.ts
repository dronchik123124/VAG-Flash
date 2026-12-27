import { garage } from '#lib/garage/garage.svelte.ts';
import { m } from '#lib/paraglide/messages.js';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ai } from './ai.svelte.ts';
import { assistant } from './assistant.svelte.ts';
import AssistantChat from './AssistantChat.svelte';
import { MAX_PHOTOS } from './image.ts';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('$app/state', () => ({ page: { route: { id: null }, params: {} } }));
// jsdom has no canvas to encode with.
vi.mock('./image.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./image.ts')>()),
  encodePhoto: (file: File) =>
    file.name.startsWith('broken')
      ? Promise.reject(new Error('unreadable image'))
      : Promise.resolve({
          url: `data:image/jpeg;base64,${file.name}`,
          mediaType: 'image/jpeg',
          data: file.name
        })
}));

const photo = (name: string) => new File(['x'], name, { type: 'image/jpeg' });
const number = (n: number) => ({ number: n });

beforeEach(() => {
  vi.spyOn(ai, 'load').mockResolvedValue(true);
  vi.spyOn(garage, 'load').mockResolvedValue();
  ai.status = { has_key: true, keychain_available: true, model: 'claude-haiku-5-5', models: [] };
});

afterEach(() => {
  ai.status = null;
  vi.restoreAllMocks();
});

function picker(container: HTMLElement): HTMLInputElement {
  return container.querySelector('input[type="file"]') as HTMLInputElement;
}

it('sends several photos, without the ones taken back', async () => {
  const user = userEvent.setup();
  const send = vi.spyOn(assistant, 'send').mockResolvedValue();
  const { container } = render(AssistantChat);
  await user.upload(picker(container), [photo('a'), photo('b')]);
  await user.upload(picker(container), photo('c'));
  expect(await screen.findByAltText(m['agent.photo_alt'](number(3)))).toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: m['agent.photo_remove'](number(2)) }));
  expect(screen.queryByAltText(m['agent.photo_alt'](number(3)))).toBeNull();
  await user.click(screen.getByRole('button', { name: m['agent.send']() }));
  expect(send).toHaveBeenCalledOnce();
  const [text, photos] = send.mock.calls[0] ?? [];
  expect(text).toBe(m['agent.photos_question']());
  expect(photos?.map((p) => p.data)).toEqual(['a', 'c']);
  expect(screen.queryByAltText(m['agent.photo_alt'](number(1)))).toBeNull();
});

it('keeps the good photos and says what was left out', async () => {
  const user = userEvent.setup();
  const { container } = render(AssistantChat);
  const files = Array.from({ length: MAX_PHOTOS + 1 }, (_, i) => photo(`p${String(i)}`));
  await user.upload(picker(container), [photo('broken'), ...files]);
  expect(await screen.findByText(m['agent.photo_failed']())).toBeInTheDocument();
  expect(screen.getByText(m['agent.photo_limit']({ count: MAX_PHOTOS }))).toBeInTheDocument();
  expect(screen.getAllByRole('img')).toHaveLength(MAX_PHOTOS);
  expect(screen.getByRole('button', { name: m['agent.photo_add']() })).toBeDisabled();
});
