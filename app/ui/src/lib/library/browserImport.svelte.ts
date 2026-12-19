import { Channel } from '@tauri-apps/api/core';
import { commands, inTauri, IpcError, unwrap, type ImportEventView } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { applyEvent, finished, initialView, type ImportView } from './browserImport.ts';

export interface ImportRequest {
  packageId: string;
  fileName: string;
  sourceId: string;
  jobId?: string;
  chooseOnly?: boolean;
  size: number | null;
}

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

class BrowserImportState {
  view = $state<ImportView | null>(null);
  error = $state<IpcError | null>(null);
  running = $state(false);
  /** The prepare job the import belongs to; another job's page must not drive it. */
  jobId = $state<string | null>(null);

  /** Opens the source page and waits until the file is in the cache. */
  async start(request: ImportRequest): Promise<boolean> {
    if (this.running || !inTauri) return false;
    this.jobId = request.jobId ?? null;
    this.view = initialView(
      request.fileName,
      request.size,
      (request.chooseOnly ?? false) || request.sourceId.startsWith('local_')
    );
    this.error = null;
    this.running = true;
    const channel = new Channel<ImportEventView>();
    channel.onmessage = (event) => {
      if (this.view) this.view = applyEvent(this.view, event);
    };
    try {
      const result = unwrap(
        await commands.browserImportStart(
          request.packageId,
          request.fileName,
          request.sourceId,
          request.jobId ?? null,
          request.chooseOnly ?? false,
          channel
        )
      );
      this.view = finished(this.view, result);
      return true;
    } catch (error) {
      const ipcError = asIpcError(error);
      // Cancelling is the user's choice, not a failure to report.
      if (ipcError.code === 'cancelled') {
        this.view = null;
      } else {
        this.error = ipcError;
        this.view = { ...this.view, phase: 'failed' };
      }
      return false;
    } finally {
      this.running = false;
    }
  }

  async chooseFile(): Promise<void> {
    if (!this.running) return;
    if (this.view) this.view = { ...this.view, local: true };
    try {
      unwrap(await commands.browserImportChooseFile(m['library.import_choose_title']()));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async confirm(accept: boolean): Promise<void> {
    if (!this.running) return;
    try {
      unwrap(await commands.browserImportConfirm(accept));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async cancel(): Promise<void> {
    if (!this.running) return;
    unwrap(await commands.browserImportCancel());
  }

  dismiss(): void {
    if (this.running) return;
    this.view = null;
    this.error = null;
    this.jobId = null;
  }
}

export const browserImport = new BrowserImportState();
