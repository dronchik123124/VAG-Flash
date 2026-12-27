import {
  commands,
  events,
  inTauri,
  type CatalogInfo,
  type Family_Serialize as Family
} from '#lib/ipc/index.ts';

export type { Family };

class CatalogState {
  info = $state<CatalogInfo | null>(null);
  families = $state<Family[]>([]);
  checking = $state(false);
  private listening = false;

  async sync(): Promise<void> {
    if (!inTauri) return;
    await this.load();
    if (this.listening) return;
    this.listening = true;
    await events.catalogUpdated.listen(() => {
      void this.load();
    });
  }

  /** Asks for a newer catalog now instead of at the next daily check. */
  async check(): Promise<void> {
    if (!inTauri || this.checking) return;
    this.checking = true;
    try {
      const info = await commands.catalogCheck();
      if (info && info.version !== this.info?.version) await this.load();
      else this.info = info ?? this.info;
    } finally {
      this.checking = false;
    }
  }

  family(id: string): Family | undefined {
    return this.families.find((f) => f.id === id);
  }

  private async load(): Promise<void> {
    const [info, families] = await Promise.all([
      commands.catalogInfo(),
      commands.catalogFamilies()
    ]);
    this.info = info;
    this.families = families;
  }
}

export const catalog = new CatalogState();
