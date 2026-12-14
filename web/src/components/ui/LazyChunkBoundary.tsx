import React, { Fragment, Suspense, useCallback, useId, useState } from 'react';
import type { ComponentType, LazyExoticComponent } from 'react';
import { AlertTriangle, RefreshCw } from 'lucide-react';
import type { RetryableLazyComponent } from '../shell/retryableLazy';
import { btnPrimaryCls } from './styles';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export interface LazyChunkBoundaryProps<T extends ComponentType<any>> {
  loader: RetryableLazyComponent<T>;
  label: string;
  fallback: React.ReactNode;
  resetKey?: string | number;
  description?: string;
  render: (Component: LazyExoticComponent<T>) => React.ReactNode;
}

interface ChunkErrorBoundaryProps {
  label: string;
  titleId: string;
  resetKey?: string | number;
  description: string;
  onError: () => void;
  onRetry: () => void;
  children: React.ReactNode;
}

interface ChunkErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
  prevResetKey?: string | number;
}

class LocalChunkErrorBoundary extends React.Component<
  ChunkErrorBoundaryProps,
  ChunkErrorBoundaryState
> {
  constructor(props: ChunkErrorBoundaryProps) {
    super(props);
    this.state = {
      hasError: false,
      errorMessage: '',
      prevResetKey: props.resetKey,
    };
  }

  static getDerivedStateFromError(error: unknown): Partial<ChunkErrorBoundaryState> {
    const msg =
      error instanceof Error
        ? error.message || '模块渲染或资源加载发生未预期异常'
        : String(error || '模块渲染或资源加载发生未预期异常');
    return { hasError: true, errorMessage: msg };
  }

  static getDerivedStateFromProps(
    props: ChunkErrorBoundaryProps,
    state: ChunkErrorBoundaryState
  ): Partial<ChunkErrorBoundaryState> | null {
    if (props.resetKey !== state.prevResetKey) {
      return {
        prevResetKey: props.resetKey,
        hasError: false,
        errorMessage: '',
      };
    }
    return null;
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error(`[StrmFlow LazyChunkBoundary:${this.props.label}]`, error, info.componentStack);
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
      <section
        role="alert"
        aria-labelledby={this.props.titleId}
        className="rounded-xl border border-red-200/80 dark:border-red-900/60 surface-elevated p-5 shadow-card animate-view-enter"
      >
        <div className="flex items-start gap-3.5">
          <div className="mt-0.5 flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-red-100 dark:border-red-900/50 bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400">
            <AlertTriangle className="h-5 w-5" aria-hidden="true" />
          </div>
          <div className="min-w-0 flex-1">
            <h3
              id={this.props.titleId}
              className="text-sm font-semibold leading-snug text-slate-900 dark:text-zinc-100"
            >
              {this.props.label} 加载失败
            </h3>
            <p className="mt-1 text-[13px] leading-relaxed text-ink-muted">
              {this.props.description}
            </p>
          </div>
        </div>

        <div className="mt-4 rounded-lg border border-red-200/70 dark:border-red-900/50 bg-red-50/70 dark:bg-red-950/35 px-3.5 py-2.5 font-mono text-xs leading-relaxed text-red-700 dark:text-red-300 break-words">
          {this.state.errorMessage}
        </div>

        <div className="mt-4 flex items-center justify-end">
          <button type="button" onClick={this.handleRetry} className={btnPrimaryCls}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            <span>重试加载</span>
          </button>
        </div>
      </section>
    );
  }
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function LazyChunkBoundary<T extends ComponentType<any>>({
  loader,
  label,
  fallback,
  resetKey,
  description = '该子视图模块加载失败，当前面板状态已保留。',
  render,
}: LazyChunkBoundaryProps<T>) {
  const [retryNonce, setRetryNonce] = useState(0);
  const titleId = useId();

  const handleError = useCallback(() => {
    loader.reset();
  }, [loader]);

  const handleRetry = useCallback(() => {
    loader.reset();
    setRetryNonce((n) => n + 1);
  }, [loader]);

  const LazyComponent = loader.getComponent();

  return (
    <LocalChunkErrorBoundary
      label={label}
      titleId={titleId}
      resetKey={resetKey}
      description={description}
      onError={handleError}
      onRetry={handleRetry}
    >
      <Suspense fallback={fallback}>
        <Fragment key={retryNonce}>{render(LazyComponent)}</Fragment>
      </Suspense>
    </LocalChunkErrorBoundary>
  );
}
