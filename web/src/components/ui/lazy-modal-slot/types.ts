import type React from 'react';
import type { ComponentType, LazyExoticComponent } from 'react';
import type { RetryableLazyComponent } from '../../shell/retryableLazy';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export interface LazyModalSlotProps<T extends ComponentType<any>> {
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
