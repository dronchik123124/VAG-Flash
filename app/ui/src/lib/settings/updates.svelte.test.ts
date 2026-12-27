import { beforeEach, expect, it, vi } from 'vitest';
import { commands } from '#lib/ipc/index.ts';
import { Updates } from './updates.svelte.ts';
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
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
  const install = vi
    .spyOn(commands, 'installUpdate')
    .mockResolvedValue({ status: 'ok', data: null });
  await state.install();
  await state.check();
  expect(state.version).toBe('1.2.3');
  expect(install).not.toHaveBeenCalled();
  await Promise.all([state.install(), state.install()]);
  expect(install).toHaveBeenCalledExactlyOnceWith('1.2.3', expect.anything());
  expect(state.installed).toBe(true);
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
  expect(state.installed).toBe(false);
  expect(state.busy).toBe(false);
  expect(state.error).toBe('update_failed');
  await state.check();
  expect(state.version).toBe('1.2.4');
  expect(state.error).toBe('');
  expect(install).toHaveBeenCalledExactlyOnceWith('1.2.3', expect.anything());
});
