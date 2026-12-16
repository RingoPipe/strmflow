import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  ArrowDownToLine,
  ArrowDownUp,
  Bug,
  Copy,
  Download,
  Eraser,
  MoreHorizontal,
  Pause,
  Play,
  RefreshCw,
} from 'lucide-react';
import type { LogLevelStatus } from '../../api/logs';
import type { SseConnectionStatus } from '../../stores/sseLogStore';
import { SseStatusBadge } from '../SseStatusBadge';
import { FilterSelect, PageHeader, SearchField } from '../UiPrimitives';

interface LiveLogsToolbarProps {
  count: number;
  level: string;
  keyword: string;
  newestFirst: boolean;
  autoScrollLock: boolean;
  paused: boolean;
  pausedDelta: number;
  sseStatus?: SseConnectionStatus;
  logLevelStatus?: LogLevelStatus | null;
  logLevelBusy?: boolean;
  onChangeRuntimeLogLevel?: (level: string) => void;
  onReconnect?: () => void;
  onLevelChange: (level: string) => void;
  onKeywordChange: (keyword: string) => void;
  onToggleSortOrder: () => void;
  onToggleAutoScrollLock: () => void;
  onTogglePause: () => void;
  onCopyVisible: () => void;
  onExportLogs: () => void;
  onClearBuffer: () => void;
}

const compactBtnCls =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong active:scale-[0.98] disabled:opacity-45 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary transition-colors duration-150 shrink-0';

const compactDangerBtnCls =
  'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-default bg-surface-card hover:border-border-danger hover:bg-surface-danger hover:text-ink-danger active:scale-[0.98] disabled:opacity-45 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-muted transition-colors duration-150 shrink-0';

export function LiveLogsToolbar({
  count,
  level,
  keyword,
  newestFirst,
  autoScrollLock,
  paused,
  pausedDelta,
  sseStatus = 'connected',
  logLevelStatus = null,
  logLevelBusy = false,
  onChangeRuntimeLogLevel,
  onReconnect,
  onLevelChange,
  onKeywordChange,
  onToggleSortOrder,
  onToggleAutoScrollLock,
  onTogglePause,
  onCopyVisible,
  onExportLogs,
  onClearBuffer,
}: LiveLogsToolbarProps) {
  const effectiveLevel = (logLevelStatus?.effective_level ?? '').toLowerCase();
  const isDebugActive = effectiveLevel === 'debug' || effectiveLevel === 'trace';
  const isLevelOverridden = Boolean(logLevelStatus?.overridden);

  return (
    <div className="flex flex-col gap-3 shrink-0">
      <PageHeader
        title="运行日志"
        count={`${count} 条`}
        description="实时流式订阅后端同步引擎、Webhook 推送与外部服务联动日志"
        meta={
          sseStatus !== 'connected' ? (
            <div className="flex flex-wrap items-center gap-1.5">
              <SseStatusBadge status={sseStatus} variant="pill" />
              {onReconnect && (
                <button type="button" onClick={onReconnect} className={compactBtnCls}>
                  <RefreshCw
                    className={`h-3.5 w-3.5${sseStatus === 'reconnecting' ? ' animate-spin' : ''}`}
                    aria-hidden="true"
                  />
                  <span>重新连接</span>
                </button>
              )}
            </div>
          ) : undefined
        }
        actions={
          <div className="hidden md:flex items-center gap-1.5">
            <button
              type="button"
              disabled={count === 0}
              onClick={onCopyVisible}
              className={compactBtnCls}
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              <span>复制</span>
            </button>
            <button
              type="button"
              disabled={count === 0}
              onClick={onExportLogs}
              className={compactBtnCls}
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              <span>导出 .log</span>
            </button>
            <button type="button" onClick={onClearBuffer} className={compactDangerBtnCls}>
              <Eraser className="h-3.5 w-3.5" aria-hidden="true" />
              <span>清空缓冲</span>
            </button>
          </div>
        }
      />

      <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2 flex-1 min-w-0 w-full sm:w-auto">
          <FilterSelect
            label="按日志级别筛选"
            value={level}
            onChange={(e) => onLevelChange(e.target.value)}
            className="lg:h-8 max-lg:min-h-[44px] rounded-lg border border-border-default hover:border-border-strong bg-surface-card px-2.5 text-base lg:text-xs leading-normal text-ink-primary w-28 shrink-0"
          >
            <option value="ALL">全部级别</option>
            <option value="DEBUG">DEBUG</option>
            <option value="TRACE">TRACE</option>
            <option value="INFO">INFO</option>
            <option value="SUCCESS">SUCCESS</option>
            <option value="WARN">WARN</option>
            <option value="ERROR">ERROR</option>
          </FilterSelect>
          {onChangeRuntimeLogLevel && (
            <button
              type="button"
              aria-pressed={isDebugActive}
              disabled={logLevelBusy || isLevelOverridden}
              title={
                isLevelOverridden
                  ? `当前日志级别由启动参数锁定 (${logLevelStatus?.effective_level})`
                  : isDebugActive
                    ? '点击关闭 Debug 调试日志，恢复为标准 info 模式'
                    : '点击开启 Debug 调试日志模式，实时查看同步与底层追踪细节'
              }
              onClick={() => onChangeRuntimeLogLevel(isDebugActive ? 'info' : 'debug')}
              className={
                isDebugActive
                  ? 'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-strong bg-surface-accent hover:bg-surface-accent-hover disabled:opacity-50 disabled:cursor-not-allowed px-2.5 text-xs leading-none font-medium text-ink-accent transition-colors duration-150 shrink-0'
                  : compactBtnCls
              }
            >
              <Bug className="h-3.5 w-3.5" aria-hidden="true" />
              <span>
                {isLevelOverridden
                  ? `CLI: ${logLevelStatus?.effective_level}`
                  : isDebugActive
                    ? 'Debug 已开'
                    : 'Debug 模式'}
              </span>
            </button>
          )}
          <SearchField
            value={keyword}
            onChange={onKeywordChange}
            label="筛选模块或关键字"
            placeholder="筛选模块或关键字..."
            className="w-full sm:flex-1 sm:min-w-[160px] sm:max-w-xs lg:[&_input]:h-8 [&_input]:max-lg:min-h-[44px] [&_input]:text-base [&_input]:lg:text-xs"
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          <button type="button" onClick={onToggleSortOrder} className={compactBtnCls}>
            <ArrowDownUp className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{newestFirst ? '最新在前' : '最早在前'}</span>
          </button>
          {!newestFirst && (
            <button
              type="button"
              aria-pressed={autoScrollLock}
              onClick={onToggleAutoScrollLock}
              className={
                autoScrollLock
                  ? 'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-strong bg-surface-accent hover:bg-surface-accent-hover px-2.5 text-xs leading-none font-medium text-ink-accent transition-colors duration-150 shrink-0'
                  : compactBtnCls
              }
            >
              <ArrowDownToLine className="h-3.5 w-3.5" aria-hidden="true" />
              <span className="hidden sm:inline">锁定滚动</span>
              <span className="sm:hidden">锁底</span>
            </button>
          )}
          <button
            type="button"
            onClick={onTogglePause}
            className={
              paused
                ? 'inline-flex items-center justify-center gap-1.5 lg:h-8 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-warning bg-surface-warning hover:bg-surface-warning-hover px-2.5 text-xs leading-none font-medium text-ink-warning transition-colors duration-150 shrink-0'
                : compactBtnCls
            }
          >
            {paused ? (
              <>
                <Play className="h-3.5 w-3.5" aria-hidden="true" />
                <span>继续</span>
                {pausedDelta > 0 && (
                  <span className="rounded bg-surface-warning-hover px-1 py-0.5 font-mono text-[10.5px] leading-none text-ink-warning tabular-nums">
                    +{pausedDelta}
                  </span>
                )}
              </>
            ) : (
              <>
                <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                <span>暂停</span>
              </>
            )}
          </button>

          <div className="md:hidden shrink-0">
            <DropdownMenu.Root>
              <DropdownMenu.Trigger asChild>
                <button
                  type="button"
                  aria-label="更多日志操作"
                  className="inline-flex items-center justify-center max-lg:h-11 max-lg:w-11 lg:h-8 lg:w-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle text-ink-secondary transition-colors"
                >
                  <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
                </button>
              </DropdownMenu.Trigger>
              <DropdownMenu.Portal>
                <DropdownMenu.Content
                  align="end"
                  sideOffset={6}
                  className="z-50 min-w-[144px] rounded-xl border border-border-default bg-surface-elevated p-1.5 text-xs text-ink-primary shadow-popover animate-popover-in"
                >
                  <DropdownMenu.Item
                    disabled={count === 0}
                    onSelect={onCopyVisible}
                    className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] cursor-pointer data-[highlighted]:bg-surface-info data-[highlighted]:text-ink-info data-[disabled]:opacity-40"
                  >
                    <Copy className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
                    <span>复制可见日志</span>
                  </DropdownMenu.Item>
                  <DropdownMenu.Item
                    disabled={count === 0}
                    onSelect={onExportLogs}
                    className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] cursor-pointer data-[highlighted]:bg-surface-info data-[highlighted]:text-ink-info data-[disabled]:opacity-40"
                  >
                    <Download className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
                    <span>导出 .log</span>
                  </DropdownMenu.Item>
                  <DropdownMenu.Separator className="my-1 h-px bg-border-subtle" />
                  <DropdownMenu.Item
                    onSelect={onClearBuffer}
                    className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] text-ink-danger cursor-pointer data-[highlighted]:bg-surface-danger focus-visible:outline-focus-ring-danger"
                  >
                    <Eraser className="h-3.5 w-3.5" aria-hidden="true" />
                    <span>清空缓冲</span>
                  </DropdownMenu.Item>
                </DropdownMenu.Content>
              </DropdownMenu.Portal>
            </DropdownMenu.Root>
          </div>
        </div>
      </div>
    </div>
  );
}
