import { commands, inTauri, IpcError, unwrap, type AiStatus } from '#lib/ipc/index.ts';

export type TestState = 'idle' | 'testing' | 'ok' | 'failed';

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

/** Settings for the optional assistant. The key itself never comes back from Rust. */
class AiSettings {
  status = $state<AiStatus | null>(null);
  error = $state<IpcError | null>(null);
  busy = $state(false);
  test = $state<TestState>('idle');
  testError = $state<IpcError | null>(null);

  get ready(): boolean {
    return this.status?.has_key === true;
  }

  private async run(action: () => Promise<AiStatus>): Promise<boolean> {
    if (!inTauri) return false;
    this.busy = true;
    this.error = null;
    try {
      this.status = await action();
      return true;
    } catch (error) {
      this.error = asIpcError(error);
      return false;
    } finally {
      this.busy = false;
    }
  }

  load(): Promise<boolean> {
    return this.run(async () => unwrap(await commands.aiStatus()));
  }

  /** Sends the key to Rust once; the caller clears its field right after. */
  saveKey(key: string): Promise<boolean> {
    this.test = 'idle';
    return this.run(async () => unwrap(await commands.aiSaveKey(key)));
  }

  removeKey(): Promise<boolean> {
    this.test = 'idle';
    return this.run(async () => unwrap(await commands.aiRemoveKey()));
  }

  setModel(model: string): Promise<boolean> {
    this.test = 'idle';
    return this.run(async () => unwrap(await commands.aiSetModel(model)));
  }

  async testKey(): Promise<void> {
    if (!inTauri) return;
    this.test = 'testing';
    this.testError = null;
    try {
      unwrap(await commands.aiTestKey());
      this.test = 'ok';
    } catch (error) {
      this.testError = asIpcError(error);
      this.test = 'failed';
    }
  }
}

export const ai = new AiSettings();
