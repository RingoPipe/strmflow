import type { WorkflowDefinition } from '../../../types/workflows';

export const MAX_WORKFLOW_HISTORY = 50;
export const WORKFLOW_HISTORY_COALESCE_MS = 500;

export interface CommitHistoryOptions {
  coalesceKey?: string;
  timestamp?: number;
}

export interface WorkflowHistoryState {
  past: WorkflowDefinition[];
  present: WorkflowDefinition | null;
  future: WorkflowDefinition[];
  dirty: boolean;
  savedBaseline: string | null;
  lastCoalesceKey?: string | null;
  lastCommitAt?: number | null;
}

export type WorkflowHistoryAction =
  | { type: 'RESET'; draft: WorkflowDefinition | null }
  | {
      type: 'COMMIT';
      updater: (prev: WorkflowDefinition) => WorkflowDefinition;
      coalesceKey?: string;
      timestamp?: number;
    }
  | { type: 'UPDATE_PRESENT'; updater: (prev: WorkflowDefinition) => WorkflowDefinition }
  | { type: 'MARK_SAVED'; saved: WorkflowDefinition }
  | { type: 'UNDO' }
  | { type: 'REDO' };
