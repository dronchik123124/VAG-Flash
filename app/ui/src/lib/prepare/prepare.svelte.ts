import { Channel } from '@tauri-apps/api/core';
import {
  commands,
  inTauri,
  IpcError,
  unwrap,
  type DownloadEvent_Deserialize as DownloadEvent,
  type Goal,
  type GuideLanguage,
  type IdentityView,
  type JobProgress,
  type JobResult,
  type JobStage,
  type JobView_Serialize as JobView,
  type PendingFile_Serialize as PendingFile,
  type PrepareOutcome,
  type PrepareStage,
  type RecipeView_Serialize as RecipeView,
  type ReportView,
  type StepView_Serialize as StepView
} from '#lib/ipc/index.ts';
import type { Drive } from '#lib/drives/drives.svelte.ts';
import { keepGoals, stepOfStage, toggleGoal, type WizardStep } from './wizard.ts';

export type { DownloadEvent, JobView, PendingFile, RecipeView, StepView };

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

export function fileKey(packageId: string, file: string): string {
  return `${packageId}/${file}`;
}

/** One drive being built and written; `staging` covers unpacking into the staging folder. */
export interface DriveWork {
  index: number;
  running: boolean;
  phase: 'identity' | 'staging' | 'writing' | 'done' | 'failed';
  stage: JobStage;
  done: number;
  total: number;
  drive: Drive | null;
  identity: IdentityView | null;
  result: JobResult | null;
  verified: boolean;
  error: IpcError | null;
  /** Folder with the files for a drive the user prepares by hand. */
  manualPath: string | null;
}

function work(index: number): DriveWork {
  return {
    index,
    running: true,
    phase: 'staging',
    stage: 'prepare',
    done: 0,
    total: 0,
    drive: null,
    identity: null,
    result: null,
    verified: false,
    error: null,
    manualPath: null
  };
}

class PrepareState {
  step = $state<WizardStep>('unit');
  expert = $state(false);
  carId = $state<string | null>(null);
  goals = $state<Goal[]>([]);
  /** Goals the catalog has something for on this car's unit; null while loading. */
  goalOptions = $state<Goal[] | null>(null);
  /** Why no goal can be offered for this unit at all. */
  alpineFirmwareUnavailable = $state(false);
  goalsBlocked = $state<IpcError | null>(null);
  recipe = $state<RecipeView | null>(null);
  planning = $state(false);
  error = $state<IpcError | null>(null);

  job = $state<JobView | null>(null);
  unfinishedJobs = $state<JobView[]>([]);

  downloading = $state(false);
  progress = $state<Record<string, DownloadEvent>>({});
  pending = $state<PendingFile[]>([]);
  downloaded = $state(false);

  drives = $state<Record<number, DriveWork>>({});

  steps = $state<StepView[]>([]);
  stepsLanguage = $state<GuideLanguage | null>(null);

  async load(): Promise<void> {
    if (!inTauri) return;
    this.expert = await commands.getExpertMode();
    this.goals = keepGoals(this.goals, this.expert);
    try {
      this.unfinishedJobs = unwrap(await commands.prepareList(null)).filter(
        (j) => j.outcome === null
      );
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  reset(): void {
    this.step = 'unit';
    this.carId = null;
    this.goals = [];
    this.goalOptions = null;
    this.goalsBlocked = null;
    this.alpineFirmwareUnavailable = false;
    this.recipe = null;
    this.error = null;
    this.job = null;
    this.progress = {};
    this.pending = [];
    this.downloaded = false;
    this.drives = {};
    this.steps = [];
    this.stepsLanguage = null;
  }

  /** Asks the backend which goals fit the chosen car and drops the others. */
  async loadGoals(): Promise<void> {
    const carId = this.carId;
    this.alpineFirmwareUnavailable = false;
    this.goalOptions = null;
    this.goalsBlocked = null;
    if (!inTauri || carId === null) return;
    try {
      const view = unwrap(await commands.prepareGoals(carId));
      if (this.carId !== carId) return;
      this.goalOptions = view.available;
      this.alpineFirmwareUnavailable = view.alpine_firmware_unavailable;
      this.goalsBlocked = view.blocked ? new IpcError(view.blocked) : null;
      this.goals = this.goals.filter((g) => view.available.includes(g));
    } catch (error) {
      this.goalOptions = [];
      this.goalsBlocked = asIpcError(error);
    }
  }

  /** Opens the wizard at Goals for a car, from the garage. */
  forCar(id: string): void {
    this.reset();
    this.carId = id;
    this.step = 'goals';
  }

  chooseCar(id: string): void {
    if (this.carId !== id) this.recipe = null;
    this.carId = id;
  }

  setGoal(goal: Goal, on: boolean): void {
    this.goals = toggleGoal(this.goals, goal, on);
    this.recipe = null;
  }

  async plan(): Promise<boolean> {
    if (!inTauri || this.carId === null) return false;
    this.planning = true;
    this.error = null;
    this.recipe = null;
    try {
      this.recipe = unwrap(await commands.preparePlan(this.carId, this.goals));
      return true;
    } catch (error) {
      this.error = asIpcError(error);
      return false;
    } finally {
      this.planning = false;
    }
  }

  /** Creates the job; nothing is downloaded before this. */
  async start(): Promise<void> {
    if (!inTauri || this.carId === null || this.job) return;
    this.error = null;
    try {
      this.adopt(unwrap(await commands.prepareStart(this.carId, this.goals)));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async resume(jobId: string): Promise<void> {
    if (!inTauri) return;
    this.reset();
    try {
      this.adopt(unwrap(await commands.prepareGet(jobId)));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  private adopt(job: JobView): void {
    this.job = job;
    this.carId = job.car_id;
    this.goals = job.goals;
    this.recipe = job.recipe;
    this.step = stepOfStage(job.stage);
  }

  /** Follows the job to its next stage once the backend has moved it. */
  private update(job: JobView): void {
    const before = this.job?.stage;
    this.job = job;
    this.recipe = job.recipe;
    if (before !== job.stage) this.step = stepOfStage(job.stage);
  }

  async goTo(stage: PrepareStage): Promise<void> {
    if (!this.job) return;
    this.error = null;
    try {
      this.job = unwrap(await commands.prepareSetStage(this.job.id, stage));
      this.step = stepOfStage(stage);
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async download(): Promise<void> {
    if (!this.job || this.downloading) return;
    this.downloading = true;
    this.error = null;
    this.pending = [];
    const channel = new Channel<DownloadEvent>();
    channel.onmessage = (event) => {
      this.progress = { ...this.progress, [fileKey(event.package, event.file)]: event };
    };
    try {
      const summary = unwrap(await commands.prepareDownload(this.job.id, channel));
      this.pending = summary.pending;
      this.downloaded = true;
      this.update(summary.job);
    } catch (error) {
      const e = asIpcError(error);
      if (e.code !== 'download_cancelled') this.error = e;
    } finally {
      this.downloading = false;
    }
  }

  async cancel(): Promise<void> {
    if (!inTauri) return;
    unwrap(await commands.prepareCancel());
  }

  /** After a browser import: picks up files that reached the cache. */
  async refreshFiles(): Promise<void> {
    if (!this.job) return;
    try {
      const job = unwrap(await commands.prepareRefreshFiles(this.job.id));
      this.pending = this.pending.filter(
        (p) => !job.files.some((f) => f.package === p.package && f.name === p.file)
      );
      this.update(job);
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  private progressChannel(index: number): Channel<JobProgress> {
    const channel = new Channel<JobProgress>();
    channel.onmessage = (p) => {
      const w = this.drives[index];
      if (!w) return;
      w.phase = w.phase === 'identity' ? 'identity' : 'writing';
      w.stage = p.stage;
      w.done = p.done;
      w.total = p.total;
    };
    return channel;
  }

  /** A clean-mode drive: the user confirms the volume label and size first. */
  async readIdentity(index: number, drive: Drive): Promise<void> {
    const w = { ...work(index), phase: 'identity' as const, drive };
    this.drives = { ...this.drives, [index]: w };
    try {
      const identity = unwrap(
        await commands.prepareReadIdentity(drive.id, this.progressChannel(index))
      );
      const current = this.drives[index];
      if (current) {
        current.identity = identity;
        current.phase = 'staging';
        current.total = 0;
        current.running = false;
      }
    } catch (error) {
      const current = this.drives[index];
      if (current) {
        current.error = asIpcError(error);
        current.phase = 'failed';
        current.running = false;
      }
    }
  }

  async write(index: number, drive: Drive, capacityCheck: boolean): Promise<void> {
    if (!this.job) return;
    const identity = this.drives[index]?.identity ?? null;
    this.drives = { ...this.drives, [index]: { ...work(index), drive, identity } };
    const onStage = new Channel<{ done: number; total: number }>();
    onStage.onmessage = (p) => {
      const w = this.drives[index];
      if (!w || w.phase !== 'staging') return;
      w.done = p.done;
      w.total = p.total;
    };
    try {
      const result = unwrap(
        await commands.prepareWriteDrive(
          this.job.id,
          index,
          drive.id,
          { capacity_check: capacityCheck, identity },
          onStage,
          this.progressChannel(index)
        )
      );
      const w = this.drives[index];
      if (w) {
        w.result = result.result;
        w.verified = result.verified;
        w.phase = 'done';
        w.running = false;
      }
      this.update(result.job);
    } catch (error) {
      const w = this.drives[index];
      if (w) {
        w.error = asIpcError(error);
        w.phase = 'failed';
        w.running = false;
      }
    }
  }

  async stageManual(index: number): Promise<void> {
    if (!this.job) return;
    this.drives = { ...this.drives, [index]: work(index) };
    const onStage = new Channel<{ done: number; total: number }>();
    onStage.onmessage = (p) => {
      const w = this.drives[index];
      if (!w) return;
      w.done = p.done;
      w.total = p.total;
    };
    try {
      const path = unwrap(await commands.prepareStageManual(this.job.id, index, onStage));
      const w = this.drives[index];
      if (w) {
        w.manualPath = path;
        w.phase = 'done';
        w.running = false;
      }
    } catch (error) {
      const w = this.drives[index];
      if (w) {
        w.error = asIpcError(error);
        w.phase = 'failed';
        w.running = false;
      }
    }
  }

  async chooseRadio(index: number, title: string | null): Promise<void> {
    const id = this.job?.id;
    if (!id) return;
    this.error = null;
    try {
      const next = unwrap(await commands.prepareAudiDatabase(id, title));
      if (this.job?.id !== id) return;
      this.forgetDrive(index);
      this.update(next);
    } catch (error) {
      const e = asIpcError(error);
      if (this.job?.id === id && e.code !== 'cancelled') this.error = e;
    }
  }

  async confirmManual(index: number): Promise<void> {
    if (!this.job) return;
    try {
      this.update(unwrap(await commands.prepareConfirmManual(this.job.id, index)));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  forgetDrive(index: number): void {
    this.drives = Object.fromEntries(
      Object.entries(this.drives).filter(([key]) => Number(key) !== index)
    );
  }

  async loadSteps(language: GuideLanguage): Promise<void> {
    if (!this.job || this.stepsLanguage === language) return;
    this.error = null;
    try {
      this.steps = unwrap(await commands.prepareSteps(this.job.id, language));
      this.stepsLanguage = language;
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  async setStep(key: string, done: boolean): Promise<void> {
    const job = this.job;
    if (!job) return;
    // Optimistic, so the checkbox follows the key press at once.
    const before = job.steps_done;
    job.steps_done = done
      ? [...before.filter((k) => k !== key), key]
      : before.filter((k) => k !== key);
    try {
      this.job = unwrap(await commands.prepareSetStep(job.id, key, done));
    } catch (error) {
      job.steps_done = before;
      this.error = asIpcError(error);
    }
  }

  async finish(outcome: PrepareOutcome): Promise<void> {
    if (!this.job) return;
    try {
      this.job = unwrap(await commands.prepareFinish(this.job.id, outcome));
    } catch (error) {
      this.error = asIpcError(error);
    }
  }
}

export const prepare = new PrepareState();

/** Shared by the wizard and the car's history. */
export async function loadReport(jobId: string): Promise<ReportView> {
  return unwrap(await commands.prepareReport(jobId));
}

export async function listJobs(carId: string): Promise<JobView[]> {
  if (!inTauri) return [];
  return unwrap(await commands.prepareList(carId));
}

export async function deleteJob(jobId: string): Promise<void> {
  unwrap(await commands.prepareDelete(jobId));
}

export { asIpcError };
