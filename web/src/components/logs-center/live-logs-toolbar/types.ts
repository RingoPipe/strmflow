import type { LogLevelStatus } from '../../../api/logs';
import type { SseConnectionStatus } from '../../../stores/sseLogStore';
import type { LogScopeOption } from '../logsCenterHelpers';

export interface LiveLogsToolbarState {
  count: number;
  level: string;
  scope?: string;
  availableScopes?: readonly LogScopeOption[];
  keyword: string;
  newestFirst: boolean;
  autoScrollLock: boolean;
  paused: boolean;
  pausedDelta: number;
  sseStatus?: SseConnectionStatus;
  logLevelStatus?: LogLevelStatus | null;
  logLevelBusy?: boolean;
}

export interface LiveLogsToolbarActions {
  onChangeRuntimeLogLevel?: (level: string) => void;
  onReconnect?: () => void;
  onLevelChange: (level: string) => void;
  onScopeChange?: (scope: string) => void;
  onKeywordChange: (keyword: string) => void;
  onToggleSortOrder: () => void;
  onToggleAutoScrollLock: () => void;
  onTogglePause: () => void;
  onCopyVisible: () => void;
  onExportLogs: () => void;
  onClearBuffer: () => void;
}

export interface LogLevelOption {
  value: string;
  label: string;
}

export const LOG_LEVEL_OPTIONS: readonly LogLevelOption[] = [
  { value: 'ALL', label: '全部级别' },
  { value: 'DEBUG', label: 'DEBUG' },
  { value: 'TRACE', label: 'TRACE' },
  { value: 'INFO', label: 'INFO' },
  { value: 'SUCCESS', label: 'SUCCESS' },
  { value: 'WARN', label: 'WARN' },
  { value: 'ERROR', label: 'ERROR' },
];

export const COMPACT_BTN_CLS =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong active:scale-[0.98] disabled:opacity-45 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary transition-colors duration-150 shrink-0';

export const COMPACT_DANGER_BTN_CLS =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-default bg-surface-card hover:border-border-danger hover:bg-surface-danger hover:text-ink-danger active:scale-[0.98] disabled:opacity-45 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-muted transition-colors duration-150 shrink-0';

export const COMPACT_ACCENT_BTN_CLS =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-strong bg-surface-accent hover:bg-surface-accent-hover px-2.5 text-xs leading-none font-medium text-ink-accent transition-colors duration-150 shrink-0';

export const COMPACT_ACCENT_DISABLED_BTN_CLS =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-strong bg-surface-accent hover:bg-surface-accent-hover disabled:opacity-50 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-accent transition-colors duration-150 shrink-0';

export const COMPACT_WARNING_BTN_CLS =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-warning bg-surface-warning hover:bg-surface-warning-hover px-2.5 text-xs leading-none font-medium text-ink-warning transition-colors duration-150 shrink-0';

export interface RuntimeDebugButtonMeta {
  isDebugActive: boolean;
  isLevelOverridden: boolean;
  title: string;
  label: string;
  nextLevel: 'info' | 'debug';
}

export function getRuntimeDebugButtonMeta(
  logLevelStatus?: LogLevelStatus | null
): RuntimeDebugButtonMeta {
  const effectiveLevel = (logLevelStatus?.effective_level ?? '').toLowerCase();
  const isDebugActive = effectiveLevel === 'debug' || effectiveLevel === 'trace';
  const isLevelOverridden = Boolean(logLevelStatus?.overridden);

  const title = isLevelOverridden
    ? `当前日志级别由启动参数锁定 (${logLevelStatus?.effective_level})`
    : isDebugActive
      ? '点击关闭 Debug 调试日志，恢复为标准 info 模式'
      : '点击开启 Debug 调试日志模式，实时查看同步与底层追踪细节';

  const label = isLevelOverridden
    ? `CLI: ${logLevelStatus?.effective_level}`
    : isDebugActive
      ? 'Debug 已开'
      : 'Debug 模式';

  return {
    isDebugActive,
    isLevelOverridden,
    title,
    label,
    nextLevel: isDebugActive ? 'info' : 'debug',
  };
}
