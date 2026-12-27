import React from 'react';
import { AlertTriangle, RefreshCw } from 'lucide-react';
import type { ModuleTabKey } from '../../types/common';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';

interface PanelErrorBoundaryProps {
  activeTab: ModuleTabKey;
  panelLabel: string;
  onError?: () => void;
  onRetry?: () => void;
  onGoDashboard: () => void;
  children: React.ReactNode;
}

const DEFAULT_PANEL_ERROR_MESSAGE = '模块渲染或资源加载发生未预期异常';

function normalizeBoundaryErrorMessage(error: unknown): string {
  if (error instanceof Error) {
    return error.message.trim() || DEFAULT_PANEL_ERROR_MESSAGE;
  }
  if (typeof error === 'string') {
    return error.trim() || DEFAULT_PANEL_ERROR_MESSAGE;
  }
  if (error && typeof error === 'object' && 'message' in error) {
    const candidate = (error as { message?: unknown }).message;
    if (typeof candidate === 'string' && candidate.trim()) {
      return candidate.trim();
    }
  }
  return DEFAULT_PANEL_ERROR_MESSAGE;
}

interface PanelErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
  prevActiveTab: ModuleTabKey;
}

export class PanelErrorBoundary extends React.Component<
  PanelErrorBoundaryProps,
  PanelErrorBoundaryState
> {
  constructor(props: PanelErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, errorMessage: '', prevActiveTab: props.activeTab };
  }

  static getDerivedStateFromError(error: unknown): Partial<PanelErrorBoundaryState> {
    return { hasError: true, errorMessage: normalizeBoundaryErrorMessage(error) };
  }

  static getDerivedStateFromProps(
    props: PanelErrorBoundaryProps,
    state: PanelErrorBoundaryState
  ): Partial<PanelErrorBoundaryState> | null {
    if (props.activeTab !== state.prevActiveTab) {
      return {
        prevActiveTab: props.activeTab,
        hasError: false,
        errorMessage: '',
      };
    }
    return null;
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error(
      `[StrmFlow PanelErrorBoundary:${this.props.activeTab}]`,
      error,
      info.componentStack
    );
    try {
      this.props.onError?.();
    } catch {
      // Isolate boundary hook failures so the fallback UI always renders.
    }
  }

  handleRetry = () => {
    try {
      this.props.onRetry?.();
    } catch {
      // Isolate retry hook failures so boundary state can still recover.
    }
    this.setState({ hasError: false, errorMessage: '' });
  };

  handleGoDashboard = () => {
    if (this.props.activeTab === 'dashboard') {
      this.handleRetry();
      return;
    }
    this.props.onGoDashboard();
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    const titleId = `panel-error-title-${this.props.activeTab}`;
    const panelLabel = this.props.panelLabel?.trim() || '当前模块';

    return (
      <div className="flex min-h-[60vh] items-center justify-center py-8 animate-view-enter">
        <section
          role="alert"
          aria-labelledby={titleId}
          className="w-full max-w-[480px] rounded-xl border border-red-200/80 dark:border-red-900/60 surface-elevated p-6 shadow-modal"
        >
          <div className="flex items-start gap-3.5">
            <div className="mt-0.5 flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-border-danger/60 bg-surface-danger text-ink-danger">
              <AlertTriangle className="h-5 w-5" aria-hidden="true" />
            </div>
            <div className="min-w-0">
              <h2 id={titleId} className="text-[15px] font-bold leading-snug text-ink-primary">
                {panelLabel} 加载失败
              </h2>
              <p className="mt-1 text-[13px] leading-relaxed text-ink-muted">
                该模块在渲染或加载资源时发生异常。左侧导航与其他功能仍可正常使用。
              </p>
            </div>
          </div>

          <div className="mt-5 rounded-lg border border-border-danger/70 bg-surface-danger/70 px-3.5 py-2.5 font-mono text-xs leading-relaxed text-ink-danger break-words">
            {this.state.errorMessage}
          </div>

          <div className="mt-6 flex items-center justify-between gap-4">
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="rounded text-xs text-ink-muted transition-colors hover:text-ink-primary"
            >
              刷新页面
            </button>
            <div className="flex items-center gap-2.5">
              <button type="button" onClick={this.handleGoDashboard} className={btnSecondaryCls}>
                返回仪表盘
              </button>
              <button type="button" onClick={this.handleRetry} className={btnPrimaryCls}>
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                <span>重试加载</span>
              </button>
            </div>
          </div>
        </section>
      </div>
    );
  }
}
