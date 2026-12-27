import { commands, inTauri, unwrap } from '#lib/ipc/index.ts';

/** Whether the introduction was skipped. Settings can bring it back. */
class StartState {
  hidden = $state(false);

  async sync(): Promise<void> {
    if (!inTauri) return;
    this.hidden = await commands.getStartHidden();
  }

  async set(hidden: boolean): Promise<void> {
    this.hidden = hidden;
    if (!inTauri) return;
    unwrap(await commands.setStartHidden(hidden));
  }
}

export const start = new StartState();
