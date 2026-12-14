import React, { Fragment, Suspense, useCallback, useEffect, useState } from 'react';
import type { ComponentType, LazyExoticComponent } from 'react';
import { AlertTriangle, RefreshCw } from 'lucide-react';
import type { RetryableLazyComponent } from '../shell/retryableLazy';
import { Modal } from './Modal';
import { Skeleton } from './Status';
import { btnPrimaryCls, btnSecondaryCls } from './styles';

const DEFAULT_LOADING_DELAY_MS = 150;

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

function DelayedModalLoadingShell({
  open,
  label,
  delayMs,
  onClose,
}: {
  open: boolean;
  label: string;
  delayMs: number;
  onClose: () => void;
}) {
  const [visible, setVisible] = useState(delayMs <= 0 && open);

  useEffect(() => {
    if (!open) {
      setVisible(false);
      return;
    }
    if (delayMs <= 0) {
      setVisible(true);
      return;
    }
    const timer = window.setTimeout(() => {
      setVisible(true);
    }, delayMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [open, delayMs]);

  if (!open || !visible) {
    return null;
  }

  return (
    <Modal
      open={open}
      title={`正在加载 ${label}`}
      widthCls="max-w-lg"
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <div
        role="status"
        aria-busy="true"
        aria-label={`正在加载 ${label}`}
        className="space-y-3.5 py-1"
      >
        <Skeleton className="h-4 w-40" />
        <Skeleton className="h-10 w-full rounded-lg" />
        <Skeleton className="h-10 w-full rounded-lg" />
        <Skeleton className="h-10 w-3/4 rounded-lg" />
      </div>
    </Modal>
  );
}

interface ModalErrorBoundaryProps {
  open: boolean;
  label: string;
  contextDescription: string;
  onClose: () => void;
  onError: () => void;
  onRetry: () => void;
  children: React.ReactNode;
}

interface ModalErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
  prevOpen: boolean;
}

class LocalModalErrorBoundary extends React.Component<
  ModalErrorBoundaryProps,
  ModalErrorBoundaryState
> {
  constructor(props: ModalErrorBoundaryProps) {
    super(props);
    this.state = {
      hasError: false,
      errorMessage: '',
      prevOpen: props.open,
    };
  }

  static getDerivedStateFromError(error: unknown): Partial<ModalErrorBoundaryState> {
    const msg =
      error instanceof Error
        ? error.message || '窗口模块加载发生未预期异常'
        : String(error || '窗口模块加载发生未预期异常');
    return { hasError: true, errorMessage: msg };
  }

  static getDerivedStateFromProps(
    props: ModalErrorBoundaryProps,
    state: ModalErrorBoundaryState
  ): Partial<ModalErrorBoundaryState> | null {
    if (props.open !== state.prevOpen) {
      if (props.open && state.hasError) {
        return {
          prevOpen: props.open,
          hasError: false,
          errorMessage: '',
        };
      }
      return { prevOpen: props.open };
    }
    return null;
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error(`[StrmFlow LazyModalSlot:${this.props.label}]`, error, info.componentStack);
    this.props.onError();
  }

  handleRetry = () => {
    this.props.onRetry();
    this.setState({ hasError: false, errorMessage: '' });
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    return (
      <Modal
        open={this.props.open}
        title={`${this.props.label} 加载失败`}
        widthCls="max-w-[480px]"
        onClose={this.props.onClose}
        footer={
          <>
            <button type="button" onClick={this.props.onClose} className={btnSecondaryCls}>
              关闭
            </button>
            <button type="button" onClick={this.handleRetry} className={btnPrimaryCls}>
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
              <span>重试加载</span>
            </button>
          </>
        }
      >
        <div role="alert" className="space-y-4">
          <div className="flex items-start gap-3.5">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-red-100 dark:border-red-900/50 bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400">
              <AlertTriangle className="h-5 w-5" aria-hidden="true" />
            </div>
            <p className="pt-0.5 text-[13.5px] leading-relaxed text-slate-800 dark:text-zinc-200">
              该窗口模块加载失败，{this.props.contextDescription}。
            </p>
          </div>
          <div className="rounded-lg border border-red-200/70 dark:border-red-900/50 bg-red-50/70 dark:bg-red-950/35 px-3.5 py-2.5 font-mono text-xs leading-relaxed text-red-700 dark:text-red-300 break-words">
            {this.state.errorMessage}
          </div>
        </div>
      </Modal>
    );
  }
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function LazyModalSlot<T extends ComponentType<any>>({
  loader,
  open,
  label,
  onClose,
  contextDescription = '当前页面状态已保留',
  loadingDelayMs = DEFAULT_LOADING_DELAY_MS,
  render,
}: LazyModalSlotProps<T>) {
  const [retryNonce, setRetryNonce] = useState(0);

  const handleError = useCallback(() => {
    loader.reset();
  }, [loader]);

  const handleRetry = useCallback(() => {
    loader.reset();
    setRetryNonce((n) => n + 1);
  }, [loader]);

  const LazyModal = loader.getComponent();

  return (
    <LocalModalErrorBoundary
      open={open}
      label={label}
      contextDescription={contextDescription}
      onClose={onClose}
      onError={handleError}
      onRetry={handleRetry}
    >
      <Suspense
        fallback={
          <DelayedModalLoadingShell
            open={open}
            label={label}
            delayMs={loadingDelayMs}
            onClose={onClose}
          />
        }
      >
        <Fragment key={retryNonce}>{render(LazyModal)}</Fragment>
      </Suspense>
    </LocalModalErrorBoundary>
  );
}
