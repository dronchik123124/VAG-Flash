import { SvelteMap } from 'svelte/reactivity';
import { Channel } from '@tauri-apps/api/core';
import {
  commands,
  inTauri,
  IpcError,
  unwrap,
  type DownloadEvent_Deserialize as DownloadEvent,
  type Goal,
  type GoalsView_Serialize as Capabilities,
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
import { confirmed, type Drive } from '#lib/drives/drives.svelte.ts';
import { browserImport } from '#lib/library/browserImport.svelte.ts';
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
  capabilities = $state<Capabilities | null>(null);
  mapId = $state<string | null>(null);
  alpineFirmwareUnavailable = $state(false);
  goalsBlocked = $state<IpcError | null>(null);
  recipe = $state<RecipeView | null>(null);
  planning = $state(false);
  error = $state<IpcError | null>(null);

  job = $state<JobView | null>(null);
  unfinishedJobs = $state<JobView[]>([]);

  private outages = new SvelteMap<string, string>();

  deliveryResult(job: JobView, packageId: string, error?: string): void {
    const key = JSON.stringify([
      job.car_id,
      job.train_before,
      packageId,
      job.recipe.firmware_target
    ]);
    if (!error) this.outages.delete(key);
    else if (
      [
        'firmware_sources_unavailable',
        'download_http_status',
        'download_rate_limited',
        'download_unstable',
        'download_failed',
        'prepare_no_source'
      ].includes(error)
    )
      this.outages.set(key, job.id);
  }

  clearDelivery(jobId: string): void {
    for (const [key, id] of this.outages) if (id === jobId) this.outages.delete(key);
  }

  interruptedJob(train: string, packageId: string, target: string | null): string | undefined {
    return this.outages.get(JSON.stringify([this.carId, train, packageId, target]));
  }

  downloading = $state(false);
  paused = $state(false);
  rates = $state<Record<string, number>>({});
  async togglePause(): Promise<void> {
    try {
      const next = !this.paused;
      unwrap(await commands.preparePause(next));
      this.paused = next;
    } catch (error) {
      this.error = asIpcError(error);
    }
  }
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

  private goalsRequest = 0;

  reset(): void {
    if (this.job && browserImport.jobId === this.job.id) browserImport.dismiss();
    this.blocked = false;
    this.goalsRequest++;
    this.mapId = null;
    this.step = 'unit';
    this.carId = null;
    this.goals = [];
    this.goalOptions = null;
    this.goalsBlocked = null;
    this.capabilities = null;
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
    const request = ++this.goalsRequest;
    const carId = this.carId;
    this.capabilities = null;
    this.alpineFirmwareUnavailable = false;
    this.goalOptions = null;
    this.goalsBlocked = null;
    if (!inTauri || carId === null) return;
    try {
      const view = unwrap(await commands.prepareGoals(carId));
      if (this.carId !== carId || request !== this.goalsRequest) return;
      this.capabilities = view;
      if (!view.maps.some((p) => p.id === this.mapId)) this.mapId = view.maps[0]?.id ?? null;
      this.goalOptions = view.available;
      this.alpineFirmwareUnavailable = view.alpine_firmware_unavailable;
      this.goalsBlocked = view.blocked ? new IpcError(view.blocked) : null;
      this.goals = this.goals.filter((g) => view.available.includes(g));
    } catch (error) {
      if (this.carId !== carId || request !== this.goalsRequest) return;
      this.goalOptions = [];
      this.goalsBlocked = asIpcError(error);
    }
  }

  /** Set when another car or job was asked for while this one is working. */
  blocked = $state(false);

  /**
   * Opens the wizard at Goals for a car, from the garage. A running download
   * or write keeps its job on screen instead: hidden, nobody would see it end.
   */
  forCar(id: string): void {
    this.blocked = this.busy;
    if (this.busy) return;
    this.reset();
    this.carId = id;
    this.step = 'goals';
  }

  /**
   * Goals put aside while firmware went first. They live in the final job, so
   * they stay reachable from the history after a restart.
   */
  reviewDeferred(job: JobView): void {
    const journey = job.journey;
    if (!journey) return;
    this.forCar(job.car_id);
    this.goals = journey.review;
    this.mapId = journey.map_id;
  }

  chooseCar(id: string): void {
    if (this.carId !== id) this.reset();
    this.carId = id;
  }

  setGoal(goal: Goal, on: boolean): void {
    this.goals = toggleGoal(this.goals, goal, on);
    this.recipe = null;
  }

  async plan(): Promise<boolean> {
    if (!inTauri || this.carId === null) return false;
    const request = this.goalsRequest;
    this.planning = true;
    this.error = null;
    this.recipe = null;
    try {
      const result = unwrap(await commands.preparePlan(this.carId, this.goals, this.picks));
      if (request !== this.goalsRequest || this.step !== 'goals') return false;
      this.recipe = result;
      return true;
    } catch (error) {
      if (request === this.goalsRequest && this.step === 'goals') this.error = asIpcError(error);
      return false;
    } finally {
      this.planning = false;
    }
  }

  starting = $state(false);

  /** Creates the job; nothing is downloaded before this. */
  async start(): Promise<void> {
    if (!inTauri || this.carId === null || this.job || this.starting || !this.recipe) return;
    const request = this.goalsRequest;
    this.starting = true;
    this.error = null;
    try {
      const job = unwrap(
        await commands.prepareStart(this.carId, this.goals, this.picks, this.recipe)
      );
      if (request === this.goalsRequest && this.step === 'recipe') this.adopt(job);
    } catch (error) {
      if (request !== this.goalsRequest) return;
      this.error = asIpcError(error);
      // The car changed since the recipe was shown; plan again from Goals.
      if (this.error.code === 'recipe_changed') {
        this.recipe = null;
        this.step = 'goals';
      }
    } finally {
      this.starting = false;
    }
  }

  async resume(jobId: string, retry = false): Promise<void> {
    if (!inTauri) return;
    this.blocked = this.busy && this.job?.id !== jobId;
    if (this.busy) return;
    this.reset();
    const request = this.goalsRequest;
    try {
      const job = unwrap(
        retry ? await commands.prepareRetry(jobId) : await commands.prepareGet(jobId)
      );
      if (request === this.goalsRequest) this.adopt(job);
    } catch (error) {
      if (request === this.goalsRequest) this.error = asIpcError(error);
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
    if (this.currentJobId() !== job.id) return;
    const before = this.job?.stage;
    this.job = job;
    this.recipe = job.recipe;
    // After the last card is written the user still needs to see its result
    // (capacity check, verification) before moving on to the in-car steps.
    if (before === 'drives' && job.stage === 'steps' && this.step === 'drives') return;
    if (before !== job.stage) this.step = stepOfStage(job.stage);
  }

  async goTo(stage: PrepareStage): Promise<void> {
    if (!this.job || this.writing) return;
    this.error = null;
    try {
      const job = unwrap(await commands.prepareSetStage(this.job.id, stage));
      if (job.id !== this.currentJobId()) return;
      this.job = job;
      this.step = stepOfStage(stage);
    } catch (error) {
      this.error = asIpcError(error);
    }
  }

  private currentJobId() {
    return this.job?.id;
  }

  async download(): Promise<void> {
    if (!this.job || this.downloading) return;
    const id = this.job.id;
    this.downloading = true;
    this.error = null;
    this.pending = [];
    this.progress = {};
    this.rates = {};
    const samples = new SvelteMap<string, { bytes: number; time: number }>();
    const channel = new Channel<DownloadEvent>();
    channel.onmessage = (event) => {
      if (this.currentJobId() !== id) return;
      const key = fileKey(event.package, event.file);
      const now = performance.now();
      const prev = samples.get(key);
      if (event.phase !== 'downloading' || !prev || event.done < prev.bytes) {
        this.rates[key] = 0;
        if (event.phase === 'downloading') samples.set(key, { bytes: event.done, time: now });
        else samples.delete(key);
      } else if (now - prev.time >= 1000) {
        this.rates[key] = ((event.done - prev.bytes) * 1000) / (now - prev.time);
        samples.set(key, { bytes: event.done, time: now });
      }
      this.progress = { ...this.progress, [key]: event };
    };
    try {
      const summary = unwrap(await commands.prepareDownload(this.job.id, channel));
      if (this.currentJobId() !== id) return;
      for (const pkg of summary.job.recipe.packages) {
        const pending = summary.pending.filter((item) => item.package === pkg.id);
        if (!pending.length) this.deliveryResult(summary.job, pkg.id);
        for (const item of pending)
          if (item.error) this.deliveryResult(summary.job, pkg.id, item.error.code);
      }
      this.pending = summary.pending;
      this.downloaded = true;
      this.update(summary.job);
    } catch (error) {
      const e = asIpcError(error);
      if (this.currentJobId() === id && e.code !== 'download_cancelled') this.error = e;
    } finally {
      this.blocked = false;
      this.downloading = false;
      this.paused = false;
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
      if (this.currentJobId() !== job.id) return;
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
        await commands.prepareReadIdentity(confirmed(drive), this.progressChannel(index))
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

  /** Packages chosen where the unit has several to pick from. */
  private get picks(): string[] {
    return this.goals.includes('maps') && this.mapId !== null ? [this.mapId] : [];
  }

  /** Work the user would lose sight of if another job were opened now. */
  get busy(): boolean {
    return this.writing || this.downloading;
  }

  /** A drive is being read, staged or written; the stage must not change under it. */
  get writing(): boolean {
    return Object.values(this.drives).some((w) => w.running);
  }

  async write(
    index: number,
    drive: Drive,
    capacityCheck: boolean,
    cardBackup = false
  ): Promise<void> {
    if (!this.job) return;
    const jobId = this.job.id;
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
          jobId,
          index,
          confirmed(drive),
          { capacity_check: capacityCheck, identity, card_backup: cardBackup },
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
      // The backend drops the earlier record of this drive before writing.
      // update() ignores the answer if the user has left this job meanwhile.
      try {
        this.update(unwrap(await commands.prepareGet(jobId)));
      } catch {
        // The write error above is the one the user needs to see.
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
    const id = this.currentJobId();
    if (!id) return;
    this.error = null;
    try {
      const next = unwrap(await commands.prepareAudiDatabase(id, title));
      if (this.currentJobId() !== id) return;
      this.forgetDrive(index);
      this.update(next);
    } catch (error) {
      const e = asIpcError(error);
      if (this.currentJobId() === id && e.code !== 'cancelled') this.error = e;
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

  /** Another card is in the reader; the name read before was not this one's. */
  forgetIdentity(index: number): void {
    const w = this.drives[index];
    if (w) w.identity = null;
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
      const id = this.job.id;
      const steps = unwrap(await commands.prepareSteps(id, language));
      if (this.currentJobId() !== id) return;
      this.steps = steps;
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
      const changed = unwrap(await commands.prepareSetStep(job.id, key, done));
      if (this.currentJobId() === job.id && !this.job?.outcome) this.job = changed;
    } catch (error) {
      job.steps_done = before;
      this.error = asIpcError(error);
    }
  }

  installing = $state(false);

  async install(train: string, mu: string): Promise<void> {
    const job = this.job;
    if (!job || this.installing || this.carId !== job.car_id) return;
    this.installing = true;
    this.error = null;
    try {
      const next = unwrap(await commands.prepareInstall(job.id, job.car_id, train, mu));
      if (this.currentJobId() !== job.id) return;
      if (next.id !== job.id) this.reset();
      this.adopt(next);
    } catch (error) {
      if (this.currentJobId() === job.id) this.error = asIpcError(error);
    } finally {
      this.installing = false;
    }
  }

  async finish(outcome: PrepareOutcome): Promise<void> {
    if (!this.job) return;
    try {
      const job = unwrap(await commands.prepareFinish(this.job.id, outcome));
      if (job.id === this.currentJobId()) this.adopt(job);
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
  prepare.clearDelivery(jobId);
}

export { asIpcError };
