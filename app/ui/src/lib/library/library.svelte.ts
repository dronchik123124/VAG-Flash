import { Channel } from '@tauri-apps/api/core';
import { commands, inTauri, IpcError, unwrap } from '#lib/ipc/index.ts';
import type { LibraryInfo, OutcomeView, VerifyProgress } from './library.ts';

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

export interface Checking {
  id: string;
  progress: VerifyProgress | null;
}

export interface LastCheck {
  id: string;
  outcome: OutcomeView;
}

class LibraryState {
  info = $state<LibraryInfo | null>(null);
  error = $state<IpcError | null>(null);
  /** A failed action on a package that leaves the list itself valid. */
  actionError = $state<IpcError | null>(null);
  busy = $state(false);
  checking = $state<Checking | null>(null);
  lastCheck = $state<LastCheck | null>(null);

  async load(): Promise<void> {
    if (!inTauri) return;
    try {
      this.info = unwrap(await commands.libraryList());
      this.error = null;
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async verify(id: string): Promise<void> {
    if (!inTauri || this.checking) return;
    this.checking = { id, progress: null };
    this.lastCheck = null;
    this.actionError = null;
    const channel = new Channel<VerifyProgress>();
    channel.onmessage = (progress) => {
      if (this.checking?.id === id) this.checking = { id, progress };
    };
    try {
      const result = unwrap(await commands.libraryVerify(id, channel));
      this.info = result.library;
      this.lastCheck = { id, outcome: result.outcome };
    } catch (error) {
      const ipcError = asIpcError(error);
      // Cancelling is the user's choice, not a failure to report.
      if (ipcError.code !== 'cancelled') this.actionError = ipcError;
    } finally {
      this.checking = null;
    }
  }

  async cancelVerify(): Promise<void> {
    if (!this.checking) return;
    unwrap(await commands.libraryVerifyCancel());
  }

  async reveal(id: string): Promise<void> {
    if (!inTauri) return;
    try {
      unwrap(await commands.libraryReveal(id));
    } catch (error) {
      this.actionError = asIpcError(error);
    }
  }

  async remove(id: string): Promise<void> {
    if (!inTauri) return;
    this.busy = true;
    this.actionError = null;
    try {
      this.info = unwrap(await commands.libraryDelete(id));
      if (this.lastCheck?.id === id) this.lastCheck = null;
    } catch (error) {
      this.actionError = asIpcError(error);
    } finally {
      this.busy = false;
    }
  }

  dismissMessages(): void {
    this.lastCheck = null;
    this.actionError = null;
  }
}

export const library = new LibraryState();
