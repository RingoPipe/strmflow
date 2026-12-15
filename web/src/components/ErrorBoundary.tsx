import React from 'react';
import { AlertTriangle, RefreshCw } from 'lucide-react';

interface ErrorBoundaryProps {
  children: React.ReactNode;
  scope?: 'page' | 'panel';
  resetKey?: string | number;
}

interface ErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
}

const CHUNK_RELOAD_KEY = 'strmflow_chunk_reload_at';
const CHUNK_RELOAD_WINDOW_MS = 15_000;

function isChunkLoadErrorMessage(msg: string): boolean {
  const lower = msg.toLowerCase();
  return (
    lower.includes('failed to fetch dynamically imported module') ||
    lower.includes('error loading dynamically imported module') ||
    lower.includes('importing a module script failed') ||
    lower.includes('loading chunk') ||
    lower.includes('chunkloaderror')
  );
}

export class ErrorBoundary extends React.Component<ErrorBoundaryProps, ErrorBoundaryState> {
  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, errorMessage: '' };
  }

  static getDerivedStateFromError(error: unknown): ErrorBoundaryState {
    const msg =
      error instanceof Error
        ? error.message || '界面渲染发生未预期异常'
        : String(error || '界面渲染发生未预期异常');
    return { hasError: true, errorMessage: msg };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error('[StrmFlow ErrorBoundary]', error, info.componentStack);
    const msg = error instanceof Error ? `${error.name} ${error.message}` : String(error || '');
    if (isChunkLoadErrorMessage(msg) && typeof window !== 'undefined') {
      try {
        const last = Number(window.sessionStorage.getItem(CHUNK_RELOAD_KEY) || '0');
        const now = Date.now();
        if (!(now - last < CHUNK_RELOAD_WINDOW_MS)) {
          window.sessionStorage.setItem(CHUNK_RELOAD_KEY, String(now));
          window.location.reload();
        }
      } catch {
        // Ignore sessionStorage restrictions in private contexts
      }
    }
  }

  componentDidUpdate(prevProps: ErrorBoundaryProps): void {
    if (this.state.hasError && prevProps.resetKey !== this.props.resetKey) {
      this.setState({ hasError: false, errorMessage: '' });
    }
  }

  handleRetry = () => {
    this.setState({ hasError: false, errorMessage: '' });
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    const isPanel = this.props.scope === 'panel';

    return (
      <div
        role={isPanel ? 'alert' : undefined}
        className={
          isPanel
            ? 'mx-auto my-8 flex items-center justify-center p-4 text-slate-900 dark:text-zinc-100'
            : 'min-h-dvh flex items-center justify-center surface-canvas p-6 text-slate-900 dark:text-zinc-100'
        }
      >
        <div className="w-full max-w-md rounded-xl border border-red-200/90 dark:border-red-900/60 surface-elevated p-6 shadow-modal space-y-4">
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400">
              <AlertTriangle className="h-5 w-5" />
            </div>
            <div className="min-w-0">
              {isPanel ? (
                <h2 className="text-sm font-semibold text-slate-900 dark:text-zinc-100">
                  当前面板加载或渲染失败
                </h2>
              ) : (
                <h1 className="text-sm font-semibold text-slate-900 dark:text-zinc-100">
                  界面发生意外错误
                </h1>
              )}
              <p className="mt-1 text-xs text-ink-muted leading-relaxed">
                {isPanel
                  ? '该功能模块遇到异常，侧边栏和顶部导航仍可正常切换。您可以重试加载或刷新页面。'
                  : 'StrmFlow 渲染过程中遇到异常。您可以尝试恢复界面或刷新页面。'}
              </p>
            </div>
          </div>

          <div className="rounded-lg border border-red-200/70 dark:border-red-900/50 bg-red-50/70 dark:bg-red-950/35 px-3 py-2 text-xs font-mono text-red-700 dark:text-red-300 break-words">
            {this.state.errorMessage}
          </div>

          <div className="flex items-center justify-end gap-2">
            <button
              type="button"
              onClick={this.handleRetry}
              className="inline-flex items-center gap-1.5 h-8 rounded-lg border border-border-default bg-surface-card px-3 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
            >
              重试渲染
            </button>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="inline-flex items-center gap-1.5 h-8 rounded-lg bg-surface-accent px-3 text-xs font-medium text-ink-accent hover:bg-surface-accent-hover transition-colors"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              刷新页面
            </button>
          </div>
        </div>
      </div>
    );
  }
}
