import { Channel } from '@tauri-apps/api/core';
import { commands, inTauri, IpcError, unwrap, type UpdateProgress } from '#lib/ipc/index.ts';

export class Updates {
  version = $state<string | null>(null);
  busy = $state(false);
  checked = $state(false);
  installed = $state(false);
  error = $state('');
  progress = $state<UpdateProgress | null>(null);
  async check() {
    if (!inTauri || this.busy || this.installed) return;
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
  async install() {
    if (!this.version || this.busy || this.installed) return;
    this.busy = true;
    this.error = '';
    try {
      const channel = new Channel<UpdateProgress>();
      channel.onmessage = (p) => {
        this.progress = p;
      };
      unwrap(await commands.installUpdate(this.version, channel));
      this.installed = true;
      this.version = null;
    } catch (e) {
      this.error = e instanceof IpcError ? e.code : 'update_failed';
    } finally {
      this.busy = false;
      this.progress = null;
    }
  }
}
export const updates = new Updates();
