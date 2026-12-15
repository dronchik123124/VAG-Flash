import { commands, inTauri, IpcError, unwrap } from '#lib/ipc/index.ts';

export class Updates {
  version = $state<string | null>(null);
  busy = $state(false);
  checked = $state(false);
  installed = $state(false);
  error = $state('');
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
      unwrap(await commands.installUpdate(this.version));
      this.installed = true;
      this.version = null;
    } catch (e) {
      this.error = e instanceof IpcError ? e.code : 'update_failed';
    } finally {
      this.busy = false;
    }
  }
}
export const updates = new Updates();
