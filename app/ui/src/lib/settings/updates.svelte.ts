import { Channel } from '@tauri-apps/api/core';
import { commands, inTauri, IpcError, unwrap, type UpdateProgress } from '#lib/ipc/index.ts';

export class Updates {
  version = $state<string | null>(null);
  busy = $state(false);
  checked = $state(false);
  error = $state('');
  progress = $state<UpdateProgress | null>(null);
  /** Everything is downloaded; the system may be asking for a password. */
  readonly installing = $derived(
    this.progress !== null && this.progress.done === this.progress.total
  );
  async check() {
    if (!inTauri || this.busy) return;
    this.busy = true;
    this.error = '';
    this.version = null;
    try {
      this.version = unwrap(await commands.checkUpdate());
      this.checked = true;
    } catch (e) {
      this.error = e instanceof IpcError ? e.code : 'update_failed';
    } finally {
      this.busy = false;
    }
  }
  /** The app restarts into the new version, so an answer means it did not work. */
  async install() {
    if (!this.version || this.busy) return;
    this.busy = true;
    this.error = '';
    try {
      const channel = new Channel<UpdateProgress>();
      channel.onmessage = (p) => {
        this.progress = p;
      };
      unwrap(await commands.installUpdate(this.version, channel));
    } catch (e) {
      this.error = e instanceof IpcError ? e.code : 'update_failed';
      this.busy = false;
      this.progress = null;
    }
  }
}
export const updates = new Updates();
