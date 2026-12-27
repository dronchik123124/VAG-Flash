import { beforeEach, expect, it, vi } from 'vitest';
import { commands } from '#lib/ipc/index.ts';
import { Updates } from './updates.svelte.ts';
const channels = vi.hoisted((): { onmessage: (message: unknown) => void }[] => []);
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
    constructor() {
      channels.push(this);
    }
  }
}));
vi.mock('#lib/ipc/index.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/ipc/index.ts')>()),
  inTauri: true
}));
beforeEach(() => {
  vi.restoreAllMocks();
});
it('checks without installing and requires an explicit action for the displayed version', async () => {
  const state = new Updates();
  vi.spyOn(commands, 'checkUpdate').mockResolvedValue({ status: 'ok', data: '1.2.3' });
  // The app restarts before the command could answer.
  const install = vi.spyOn(commands, 'installUpdate').mockReturnValue(new Promise(() => undefined));
  await state.install();
  await state.check();
  expect(state.version).toBe('1.2.3');
  expect(install).not.toHaveBeenCalled();
  void state.install();
  void state.install();
  expect(install).toHaveBeenCalledExactlyOnceWith('1.2.3', expect.anything());
  channels.at(-1)?.onmessage({ done: 10, total: 20 });
  expect(state.installing).toBe(false);
  channels.at(-1)?.onmessage({ done: 20, total: 20 });
  expect(state.installing).toBe(true);
  expect(state.busy).toBe(true);
});
it('clears stale offers if the feed becomes unavailable', async () => {
  const state = new Updates();
  state.version = '1.0.0';
  vi.spyOn(commands, 'checkUpdate').mockResolvedValue({
    status: 'error',
    error: { code: 'update_disabled', params: {} }
  });
  await state.check();
  expect(state.error).toBe('update_disabled');
  expect(state.version).toBeNull();
});

it('allows a fresh check after the signed update fails', async () => {
  const state = new Updates();
  vi.spyOn(commands, 'checkUpdate')
    .mockResolvedValueOnce({ status: 'ok', data: '1.2.3' })
    .mockResolvedValueOnce({ status: 'ok', data: '1.2.4' });
  const install = vi.spyOn(commands, 'installUpdate').mockResolvedValue({
    status: 'error',
    error: { code: 'update_failed', params: {} }
  });
  await state.check();
  await state.install();
  expect(state.installing).toBe(false);
  expect(state.busy).toBe(false);
  expect(state.error).toBe('update_failed');
  await state.check();
  expect(state.version).toBe('1.2.4');
  expect(state.error).toBe('');
  expect(install).toHaveBeenCalledExactlyOnceWith('1.2.3', expect.anything());
});
