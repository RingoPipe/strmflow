import {
  ArrowDownToLine,
  ArrowDownUp,
  Copy,
  Download,
  Eraser,
  Pause,
  Play,
  RefreshCw,
} from 'lucide-react';
import type { SseConnectionStatus } from '../../stores/sseLogStore';
import { SseStatusBadge } from '../SseStatusBadge';
import {
  FilterSelect,
  SearchField,
  Toolbar,
  btnDangerToolbarCls,
  btnSecondaryCls,
  selectInlineCls,
} from '../UiPrimitives';

interface LiveLogsToolbarProps {
  count: number;
  level: string;
  keyword: string;
  newestFirst: boolean;
  autoScrollLock: boolean;
  paused: boolean;
  pausedDelta: number;
  sseStatus?: SseConnectionStatus;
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

export function LiveLogsToolbar({
  count,
  level,
  keyword,
  newestFirst,
  autoScrollLock,
  paused,
  pausedDelta,
  sseStatus = 'connected',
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
  return (
    <Toolbar
      title="运行日志"
      count={count}
      left={
        <div className="flex flex-wrap items-center gap-2">
          {sseStatus !== 'connected' && (
            <>
              <SseStatusBadge status={sseStatus} variant="pill" />
              {onReconnect && (
                <button type="button" onClick={onReconnect} className={btnSecondaryCls}>
                  <RefreshCw
                    className={`h-3.5 w-3.5${sseStatus === 'reconnecting' ? ' animate-spin' : ''}`}
                    aria-hidden="true"
                  />
                  <span>重新连接</span>
                </button>
              )}
            </>
          )}
          <FilterSelect
            label="按日志级别筛选"
            value={level}
            onChange={(e) => onLevelChange(e.target.value)}
            className={`${selectInlineCls} w-28`}
          >
            <option value="ALL">全部级别</option>
            <option value="INFO">INFO</option>
            <option value="SUCCESS">SUCCESS</option>
            <option value="WARN">WARN</option>
            <option value="ERROR">ERROR</option>
          </FilterSelect>
          <SearchField
            value={keyword}
            onChange={onKeywordChange}
            label="筛选模块或关键字"
            placeholder="筛选模块或关键字..."
            className="w-56"
          />
        </div>
      }
      right={
        <>
          <button type="button" onClick={onToggleSortOrder} className={btnSecondaryCls}>
            <ArrowDownUp className="h-3.5 w-3.5" />
            {newestFirst ? '最新在前' : '最早在前'}
          </button>
          {!newestFirst && (
            <button
              type="button"
              aria-pressed={autoScrollLock}
              onClick={onToggleAutoScrollLock}
              className={
                autoScrollLock
                  ? 'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-info bg-surface-info hover:bg-surface-info-hover px-3.5 text-[13px] leading-none font-semibold text-ink-info shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-150 shrink-0'
                  : btnSecondaryCls
              }
            >
              <ArrowDownToLine className="h-3.5 w-3.5" />
              锁定滚动
            </button>
          )}
          <button
            type="button"
            onClick={onTogglePause}
            className={
              paused
                ? 'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-warning bg-surface-warning hover:bg-surface-warning-hover px-3.5 text-[13px] leading-none font-medium text-ink-warning shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/40 transition-all duration-150 shrink-0'
                : btnSecondaryCls
            }
          >
            {paused ? (
              <>
                <Play className="h-3.5 w-3.5" />
                <span>继续</span>
                {pausedDelta > 0 && (
                  <span className="rounded-md bg-amber-200/85 dark:bg-amber-900/80 px-1.5 py-0.5 font-mono text-[11px] leading-none text-amber-900 dark:text-amber-200 tabular-nums">
                    +{pausedDelta}
                  </span>
                )}
              </>
            ) : (
              <>
                <Pause className="h-3.5 w-3.5" />
                <span>暂停</span>
              </>
            )}
          </button>
          <button
            type="button"
            disabled={count === 0}
            onClick={onCopyVisible}
            className={btnSecondaryCls}
          >
            <Copy className="h-3.5 w-3.5" />
            复制
          </button>
          <button
            type="button"
            disabled={count === 0}
            onClick={onExportLogs}
            className={btnSecondaryCls}
          >
            <Download className="h-3.5 w-3.5" />
            导出 .log
          </button>
          <button type="button" onClick={onClearBuffer} className={btnDangerToolbarCls}>
            <Eraser className="h-3.5 w-3.5" />
            清空缓冲
          </button>
        </>
      }
    />
  );
}
