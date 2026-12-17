import type {
  DownloadPhase,
  Filesystem,
  Goal,
  MediumRole,
  PackageKind,
  PrepareOutcome,
  PrepareStage,
  StepPart,
  StepType
} from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import type { WizardStep } from './wizard.ts';

export function wizardStepLabel(step: WizardStep): string {
  switch (step) {
    case 'unit':
      return m['prepare.step_unit']();
    case 'goals':
      return m['prepare.step_goals']();
    case 'recipe':
      return m['prepare.step_recipe']();
    case 'download':
      return m['prepare.step_download']();
    case 'drives':
      return m['prepare.step_drives']();
    case 'steps':
      return m['prepare.step_steps']();
  }
}

export function goalLabel(goal: Goal): string {
  switch (goal) {
    case 'firmware':
      return m['prepare.goal_firmware']();
    case 'toolbox':
      return m['prepare.goal_toolbox']();
    case 'maps':
      return m['prepare.goal_maps']();
    case 'poi':
      return m['prepare.goal_poi']();
    case 'logos':
      return m['prepare.goal_logos']();
    case 'station_database':
      return m['prepare.rsdb']();
    case 'gracenote':
      return m['prepare.goal_gracenote']();
    case 'activation':
      return m['prepare.goal_activation']();
    case 'region_conversion':
      return m['prepare.goal_region_conversion']();
  }
}

export function goalHint(goal: Goal): string {
  switch (goal) {
    case 'firmware':
      return m['prepare.goal_firmware_hint']();
    case 'toolbox':
      return m['prepare.goal_toolbox_hint']();
    case 'maps':
      return m['prepare.goal_maps_hint']();
    case 'poi':
      return m['prepare.goal_poi_hint']();
    case 'logos':
      return m['prepare.goal_logos_hint']();
    case 'station_database':
      return m['prepare.rsdb_hint']();
    case 'gracenote':
      return m['prepare.goal_gracenote_hint']();
    case 'activation':
      return m['prepare.goal_activation_hint']();
    case 'region_conversion':
      return m['prepare.goal_region_conversion_hint']();
  }
}

export function kindLabel(kind: PackageKind): string {
  return goalLabel(kind);
}

export function roleLabel(role: MediumRole): string {
  switch (role) {
    case 'toolbox':
      return m['prepare.role_toolbox']();
    case 'firmware':
      return m['prepare.role_firmware']();
    case 'maps':
      return m['prepare.role_maps']();
    case 'extras':
      return m['prepare.role_extras']();
  }
}

export function filesystemLabel(filesystem: Filesystem): string {
  switch (filesystem) {
    case 'fat32':
      return 'FAT32';
    case 'exfat':
      return 'exFAT';
    case 'ntfs':
      return 'NTFS';
  }
}

export function phaseLabel(phase: DownloadPhase): string {
  switch (phase) {
    case 'queued':
      return m['prepare.phase_queued']();
    case 'connecting':
      return m['prepare.phase_connecting']();
    case 'downloading':
      return m['prepare.phase_downloading']();
    case 'paused':
      return m['prepare.phase_paused']();
    case 'retrying':
      return m['prepare.phase_retrying']();
    case 'verifying':
      return m['prepare.phase_verifying']();
    case 'done':
      return m['prepare.phase_done']();
  }
}

export function partLabel(part: StepPart): string {
  switch (part) {
    case 'steps':
      return m['steps.part_steps']();
    case 'if_it_fails':
      return m['steps.part_if_it_fails']();
    case 'after_update':
      return m['steps.part_after_update']();
  }
}

export function stepKindLabel(kind: StepType): string {
  switch (kind) {
    case 'prepare':
      return m['steps.kind_prepare']();
    case 'car_action':
      return m['steps.kind_car_action']();
    case 'menu_path':
      return m['steps.kind_menu_path']();
    case 'wait':
      return m['steps.kind_wait']();
    case 'check':
      return m['steps.kind_check']();
    case 'warning':
      return m['steps.kind_warning']();
    case 'decision':
      return m['steps.kind_decision']();
  }
}

export function outcomeLabel(outcome: PrepareOutcome | null | undefined): string {
  switch (outcome) {
    case 'success':
      return m['history.outcome_success']();
    case 'failed':
      return m['history.outcome_failed']();
    case 'cancelled':
      return m['history.outcome_cancelled']();
    default:
      return m['history.outcome_unfinished']();
  }
}

export function stageLabel(stage: PrepareStage): string {
  switch (stage) {
    case 'download':
      return m['prepare.step_download']();
    case 'drives':
      return m['prepare.step_drives']();
    case 'steps':
      return m['prepare.step_steps']();
    case 'done':
      return m['history.stage_done']();
  }
}
