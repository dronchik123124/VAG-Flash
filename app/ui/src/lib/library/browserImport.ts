import type { ImportEventView, ImportResult, RejectionView } from '#lib/ipc/index.ts';

export type ImportPhase =
  'inspecting' | 'waiting' | 'downloading' | 'checking' | 'confirm' | 'done' | 'failed';

export interface Candidate {
  name: string;
  size: number;
  sha256: string;
}

export interface Rejected {
  name: string;
  reason: RejectionView;
}

export interface ImportView {
  /** The catalog's file name and size, shown while waiting. */
  file: string;
  size: number | null;
  phase: ImportPhase;
  /** The user picked the file on disk instead of downloading it. */
  local: boolean;
  fallback: boolean;
  downloaded: number;
  checkingName: string;
  done: number;
  total: number;
  candidate: Candidate | null;
  /** The last file that was looked at and turned down. */
  rejected: Rejected | null;
  result: ImportResult | null;
}

export function initialView(file: string, size: number | null, local = false): ImportView {
  return {
    file,
    size,
    phase: 'waiting',
    local,
    fallback: false,
    downloaded: 0,
    checkingName: '',
    done: 0,
    total: 0,
    candidate: null,
    rejected: null,
    result: null
  };
}

export function applyEvent(view: ImportView, event: ImportEventView): ImportView {
  switch (event.kind) {
    case 'fallback':
      return { ...view, fallback: true };
    case 'inspecting':
      return { ...view, phase: 'inspecting', candidate: null, rejected: null };
    case 'waiting':
      return { ...view, phase: 'waiting' };
    case 'downloading':
      return { ...view, phase: 'downloading', downloaded: event.size };
    case 'checking':
      return {
        ...view,
        phase: 'checking',
        checkingName: event.name,
        done: event.done,
        total: event.total,
        candidate: null
      };
    case 'rejected':
      return {
        ...view,
        phase: 'waiting',
        candidate: null,
        rejected: { name: event.name, reason: event.reason }
      };
    case 'needs_confirmation':
      return {
        ...view,
        phase: 'confirm',
        candidate: { name: event.name, size: event.size, sha256: event.sha256 }
      };
  }
}

export function finished(view: ImportView, result: ImportResult): ImportView {
  return { ...view, phase: 'done', result, candidate: null };
}
