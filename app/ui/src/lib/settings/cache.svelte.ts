import {
  commands,
  inTauri,
  IpcError,
  unwrap,
  type CacheInfo_Serialize as CacheInfo
} from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';

export type { CacheInfo };

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

class CacheState {
  info = $state<CacheInfo | null>(null);
  error = $state<IpcError | null>(null);
  busy = $state(false);

  private async run(action: () => Promise<CacheInfo | null>): Promise<void> {
    if (!inTauri) return;
    this.busy = true;
    this.error = null;
    try {
      const info = await action();
      if (info) this.info = info;
    } catch (error) {
      this.error = asIpcError(error);
    } finally {
      this.busy = false;
    }
  }

  load(): Promise<void> {
    return this.run(async () => unwrap(await commands.cacheInfo()));
  }

  chooseFolder(): Promise<void> {
    return this.run(async () =>
      unwrap(await commands.cacheChooseFolder(m['settings.cache_choose_title']()))
    );
  }

  useDefaultFolder(): Promise<void> {
    return this.run(async () => unwrap(await commands.cacheUseDefaultFolder()));
  }

  clear(): Promise<void> {
    return this.run(async () => unwrap(await commands.cacheClear()));
  }
}

export const cache = new CacheState();
