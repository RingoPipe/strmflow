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
const FALLBACK_ERROR_MESSAGE = '界面渲染发生未预期异常';
const MAX_ERROR_MESSAGE_LENGTH = 240;

const SENSITIVE_PARAM_RE =
  /([?&]|\b)(access_token|refresh_token|api_key|apikey|token|password|secret|authorization)=([^&\s]+)/gi;
const BEARER_TOKEN_RE = /\b(Bearer)\s+[A-Za-z0-9\-._~+/]+=*/gi;

function extractRawErrorText(error: unknown): string {
  if (error instanceof Error) {
    return typeof error.message === 'string' ? error.message : '';
  }
  if (typeof error === 'string') {
    return error;
  }
  if (error === null || error === undefined) {
    return '';
  }
  if (typeof error === 'object') {
    try {
      if ('message' in error) {
        const msg = (error as { message?: unknown }).message;
        if (typeof msg === 'string') {
          return msg;
        }
      }
    } catch {
      return '';
    }
  }
  try {
    return String(error);
  } catch {
    return '';
  }
}

function sanitizeErrorMessage(error: unknown): string {
  const raw = extractRawErrorText(error);
  const lines = raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0 && !/^at\s+/i.test(line));
  const summary = (lines[0] ?? '')
    .replace(BEARER_TOKEN_RE, '$1 [REDACTED]')
    .replace(SENSITIVE_PARAM_RE, '$1$2=[REDACTED]')
    .replace(/\s+/g, ' ')
    .trim();
  if (!summary) {
    return FALLBACK_ERROR_MESSAGE;
  }
  if (summary.length > MAX_ERROR_MESSAGE_LENGTH) {
    return `${summary.slice(0, MAX_ERROR_MESSAGE_LENGTH)}…`;
  }
  return summary;
}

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
  private readonly headingRef = React.createRef<HTMLHeadingElement>();

  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, errorMessage: '' };
  }

  static getDerivedStateFromError(error: unknown): ErrorBoundaryState {
    return { hasError: true, errorMessage: sanitizeErrorMessage(error) };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error('[StrmFlow ErrorBoundary]', error, info.componentStack);
    this.headingRef.current?.focus();
    const rawText = extractRawErrorText(error);
    const msg = error instanceof Error ? `${error.name} ${rawText}` : rawText;
    if (isChunkLoadErrorMessage(msg) && typeof window !== 'undefined') {
      try {
        const last = Number(window.sessionStorage.getItem(CHUNK_RELOAD_KEY) || '0');
        const now = Date.now();
        const withinCooldown =
          Number.isFinite(last) && now >= last && now - last < CHUNK_RELOAD_WINDOW_MS;
        if (!withinCooldown) {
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

  handleReload = () => {
    if (typeof window !== 'undefined') {
      window.location.reload();
    }
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    const isPanel = this.props.scope === 'panel';

    return (
      <div
        role="alert"
        className={
          isPanel
            ? 'mx-auto my-8 flex items-center justify-center p-4 text-ink-primary'
            : 'sf-min-h-viewport flex items-center justify-center surface-canvas p-6 text-ink-primary'
        }
      >
        <div className="w-full max-w-md rounded-xl border border-border-danger/90 surface-elevated p-6 shadow-modal space-y-4">
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-surface-danger text-ink-danger">
              <AlertTriangle aria-hidden="true" className="h-5 w-5" />
            </div>
            <div className="min-w-0">
              {isPanel ? (
                <h2
                  ref={this.headingRef}
                  tabIndex={-1}
                  className="text-sm font-semibold text-ink-primary"
                >
                  当前面板加载或渲染失败
                </h2>
              ) : (
                <h1
                  ref={this.headingRef}
                  tabIndex={-1}
                  className="text-sm font-semibold text-ink-primary"
                >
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

          <div className="rounded-lg border border-border-danger/70 bg-surface-danger/70 px-3 py-2 text-xs font-mono text-ink-danger break-words">
            {this.state.errorMessage}
          </div>

          <div className="flex items-center justify-end gap-2">
            <button
              type="button"
              onClick={this.handleRetry}
              className="inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-default bg-surface-card px-3 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
            >
              重试渲染
            </button>
            <button
              type="button"
              onClick={this.handleReload}
              className="inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg bg-surface-accent px-3 text-xs font-medium text-ink-accent hover:bg-surface-accent-hover transition-colors"
            >
              <RefreshCw aria-hidden="true" className="h-3.5 w-3.5" />
              刷新页面
            </button>
          </div>
        </div>
      </div>
    );
  }
}
