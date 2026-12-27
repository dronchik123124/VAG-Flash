import { m } from '#lib/paraglide/messages.js';
import { render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { assistant, type Exchange } from './assistant.svelte.ts';
import { toolLabel } from './labels.ts';
import WebSources from './WebSources.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('$app/state', () => ({ page: { route: { id: null }, params: {} } }));

it('collects the web pages an answer rests on, each once', () => {
  const exchange: Exchange = {
    question: 'q',
    photos: [],
    parts: [],
    sources: [],
    finish: null,
    error: null
  };
  const source = { kind: 'source', url: 'https://www.example.org/maps', title: 'Maps' } as const;
  assistant.apply(exchange, { kind: 'tool', id: 's', name: 'web_search', status: 'running' });
  assistant.apply(exchange, { kind: 'tool', id: 's', name: 'web_search', status: 'done' });
  assistant.apply(exchange, { kind: 'text', text: 'New maps ' });
  assistant.apply(exchange, source);
  assistant.apply(exchange, { kind: 'text', text: 'are out.' });
  assistant.apply(exchange, source);
  expect(exchange.parts).toEqual([
    { kind: 'tool', id: 's', name: 'web_search', status: 'done' },
    { kind: 'text', text: 'New maps are out.' }
  ]);
  expect(exchange.sources).toEqual([{ url: source.url, title: 'Maps' }]);
  expect(toolLabel('web_search')).toBe(m['agent.tool_web_search']());
});

it('names every source but opens only secure pages', () => {
  render(WebSources, {
    sources: [
      { url: 'https://www.example.org/maps', title: 'Maps' },
      { url: 'http://old.example.org/', title: 'Old forum' }
    ]
  });
  expect(screen.getByRole('button', { name: 'Maps · example.org' })).toBeInTheDocument();
  expect(screen.getByText(/Old forum/)).toBeInTheDocument();
  expect(screen.getAllByRole('button')).toHaveLength(1);
});
