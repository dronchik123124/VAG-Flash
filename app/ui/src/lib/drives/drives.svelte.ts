import { Channel } from '@tauri-apps/api/core';
import {
  commands,
  events,
  inTauri,
  IpcError,
  unwrap,
  type BackupView_Serialize as Backup,
  type ConfirmedDrive,
  type DriveView_Serialize as Drive,
  type FormatRequest,
  type JobProgress,
  type JobResult,
  type JobStage
} from '#lib/ipc/index.ts';

export type { Backup, Drive, FormatRequest, JobResult, JobStage };

export type JobKind = 'format' | 'backup';

/** What the backend checks before writing, so a reused id cannot point at another device. */
export function confirmed(drive: Drive): ConfirmedDrive {
  return { id: drive.id, model: drive.model, size: drive.size, label: drive.label };
}

/** An unmounted card has no name, so only two different names mean another card. */
export function sameDrive(a: Drive, b: Drive): boolean {
  return (
    a.id === b.id &&
    a.model === b.model &&
    a.size === b.size &&
    (a.label === null || b.label === null || a.label === b.label)
  );
}

export interface JobState {
  kind: JobKind;
  drive: Drive;
  stages: JobStage[];
  stage: JobStage;
  done: number;
  total: number;
  running: boolean;
  result: JobResult | null;
  error: IpcError | null;
}

/** Stages in the order the writer reports them. Eject is macOS only. */
export function formatStages(capacityCheck: boolean, ejects: boolean): JobStage[] {
  return [
    'prepare',
    ...(capacityCheck ? (['capacity'] as const) : []),
    'format',
    'write',
    'verify',
    ...(ejects ? (['eject'] as const) : [])
  ];
}

export const ejects = typeof navigator !== 'undefined' && /Mac/.test(navigator.userAgent);

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

class DrivesState {
  drives = $state<Drive[]>([]);
  error = $state<IpcError | null>(null);
  loaded = $state(false);
  backups = $state<Backup[]>([]);
  backupsError = $state<IpcError | null>(null);
  job = $state<JobState | null>(null);
  private listening = false;

  async load(): Promise<void> {
    if (!inTauri) {
      this.loaded = true;
      return;
    }
    if (!this.listening) {
      this.listening = true;
      await events.drivesChanged.listen(({ payload }) => {
        this.drives = payload.drives;
        this.error = payload.error ? new IpcError(payload.error) : null;
      });
    }
    try {
      this.drives = unwrap(await commands.drivesList());
      this.error = null;
    } catch (error) {
      this.error = asIpcError(error);
    } finally {
      this.loaded = true;
    }
    await this.loadBackups();
  }

  async loadBackups(): Promise<void> {
    if (!inTauri) return;
    try {
      this.backups = unwrap(await commands.driveBackups());
      this.backupsError = null;
    } catch (error) {
      this.backupsError = asIpcError(error);
    }
  }

  get busy(): boolean {
    return this.job?.running ?? false;
  }

  private start(kind: JobKind, drive: Drive, stages: JobStage[]): Channel<JobProgress> {
    this.job = {
      kind,
      drive,
      stages,
      stage: 'prepare',
      done: 0,
      total: 1,
      running: true,
      result: null,
      error: null
    };
    const channel = new Channel<JobProgress>();
    channel.onmessage = (progress) => {
      if (!this.job) return;
      this.job.stage = progress.stage;
      this.job.done = progress.done;
      this.job.total = progress.total;
    };
    return channel;
  }

  async format(drive: Drive, request: FormatRequest): Promise<void> {
    if (this.busy) return;
    const channel = this.start('format', drive, formatStages(request.capacity_check, ejects));
    try {
      const result = unwrap(await commands.driveFormat(confirmed(drive), request, channel));
      if (this.job) this.job.result = result;
    } catch (error) {
      if (this.job) this.job.error = asIpcError(error);
    } finally {
      if (this.job) this.job.running = false;
    }
  }

  async saveBackup(drive: Drive, carId: string | null): Promise<boolean> {
    if (this.busy) return false;
    const channel = this.start('backup', drive, ['prepare']);
    try {
      unwrap(await commands.driveSaveBackup(confirmed(drive), carId, channel));
      return true;
    } catch (error) {
      if (this.job) this.job.error = asIpcError(error);
      return false;
    } finally {
      if (this.job) this.job.running = false;
      await this.loadBackups();
    }
  }

  dismissJob(): void {
    if (!this.busy) this.job = null;
  }
}

export const drives = new DrivesState();
