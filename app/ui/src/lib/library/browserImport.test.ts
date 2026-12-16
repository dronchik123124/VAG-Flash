import { describe, expect, it } from 'vitest';
import { applyEvent, finished, initialView } from './browserImport.ts';

describe('browser import view', () => {
  it('starts waiting for the catalog file', () => {
    const view = initialView('maps.7z', 1000);
    expect(view.phase).toBe('waiting');
    expect(view.file).toBe('maps.7z');
    expect(view.size).toBe(1000);
  });

  it('follows a download through checking to the confirmation question', () => {
    let view = initialView('maps.7z', null);
    view = applyEvent(view, { kind: 'downloading', name: 'maps.7z.part', size: 400 });
    expect(view.phase).toBe('downloading');
    expect(view.downloaded).toBe(400);
    view = applyEvent(view, { kind: 'checking', name: 'maps.7z', done: 10, total: 100 });
    expect(view).toMatchObject({
      phase: 'checking',
      checkingName: 'maps.7z',
      done: 10,
      total: 100
    });
    view = applyEvent(view, {
      kind: 'needs_confirmation',
      name: 'maps.7z',
      size: 100,
      sha256: 'ab'
    });
    expect(view.phase).toBe('confirm');
    expect(view.candidate).toEqual({ name: 'maps.7z', size: 100, sha256: 'ab' });
  });

  it('goes back to waiting and remembers a rejected file', () => {
    let view = applyEvent(initialView('maps.7z', 100), {
      kind: 'needs_confirmation',
      name: 'maps.7z',
      size: 100,
      sha256: 'ab'
    });
    view = applyEvent(view, { kind: 'rejected', name: 'maps.7z', reason: { kind: 'declined' } });
    expect(view.phase).toBe('waiting');
    expect(view.candidate).toBeNull();
    expect(view.rejected).toEqual({ name: 'maps.7z', reason: { kind: 'declined' } });
  });

  it('ends with the cache result', () => {
    const result = { package: 'p', file: 'maps.7z', size: 100, sha256: 'ab', verified: true };
    const view = finished(initialView('maps.7z', 100), result);
    expect(view.phase).toBe('done');
    expect(view.result).toEqual(result);
  });
});

it('keeps the fallback visible and clears confirmation during archive inspection', () => {
  const fallback = applyEvent(initialView('firmware.7z', null), { kind: 'fallback' });
  const waiting = applyEvent(fallback, { kind: 'waiting' });
  expect(waiting.fallback).toBe(true);
  const question = applyEvent(waiting, {
    kind: 'needs_confirmation',
    name: 'stock.7z',
    size: 1,
    sha256: 'aa'
  });
  expect(applyEvent(question, { kind: 'inspecting' })).toMatchObject({
    phase: 'inspecting',
    candidate: null
  });
});
