import type React from 'react';
import type { LazyExoticComponent, lazy } from 'react';
import type { RetryableLazyComponent } from '../../shell/retryableLazy';

export type LazyModalComponentConstraint = Parameters<typeof lazy>[0] extends () => Promise<{
  default: infer C;
}>
  ? C
  : never;

export interface LazyModalSlotProps<T extends LazyModalComponentConstraint> {
  loader: RetryableLazyComponent<T>;
  open: boolean;
  label: string;
  onClose: () => void;
  contextDescription?: string;
  loadingDelayMs?: number;
  render: (Component: LazyExoticComponent<T>) => React.ReactNode;
}

export interface ModalErrorBoundaryProps {
  open: boolean;
  label: string;
  contextDescription: string;
  onClose: () => void;
  onError: () => void;
  onRetry: () => void;
  children: React.ReactNode;
}

export interface ModalErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
  prevOpen: boolean;
}
