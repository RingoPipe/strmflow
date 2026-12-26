import {
  ArrowDownToLine,
  ArrowDownUp,
  Copy,
  Download,
  Eraser,
  MoreHorizontal,
  Pause,
  Play,
} from 'lucide-react';
import { PopoverMenu, PopoverMenuItem, PopoverMenuSeparator } from '../../ui/PopoverMenu';
import { COMPACT_ACCENT_BTN_CLS, COMPACT_BTN_CLS, COMPACT_WARNING_BTN_CLS } from './types';

interface LiveLogsStreamControlsProps {
  count: number;
  newestFirst: boolean;
  autoScrollLock: boolean;
  paused: boolean;
  pausedDelta: number;
  onToggleSortOrder: () => void;
  onToggleAutoScrollLock: () => void;
  onTogglePause: () => void;
  onCopyVisible: () => void;
  onExportLogs: () => void;
  onClearBuffer: () => void;
}

export function LiveLogsStreamControls({
  count,
  newestFirst,
  autoScrollLock,
  paused,
  pausedDelta,
  onToggleSortOrder,
  onToggleAutoScrollLock,
  onTogglePause,
  onCopyVisible,
  onExportLogs,
  onClearBuffer,
}: LiveLogsStreamControlsProps) {
  return (
    <div className="flex flex-wrap items-center gap-1.5 shrink-0">
      <button type="button" onClick={onToggleSortOrder} className={COMPACT_BTN_CLS}>
        <ArrowDownUp className="h-3.5 w-3.5" aria-hidden="true" />
        <span>{newestFirst ? '最新在前' : '最早在前'}</span>
      </button>
      {!newestFirst && (
        <button
          type="button"
          aria-pressed={autoScrollLock}
          onClick={onToggleAutoScrollLock}
          className={autoScrollLock ? COMPACT_ACCENT_BTN_CLS : COMPACT_BTN_CLS}
        >
          <ArrowDownToLine className="h-3.5 w-3.5" aria-hidden="true" />
          <span className="hidden sm:inline">锁定滚动</span>
          <span className="sm:hidden">锁底</span>
        </button>
      )}
      <button
        type="button"
        aria-pressed={paused}
        onClick={onTogglePause}
        className={paused ? COMPACT_WARNING_BTN_CLS : COMPACT_BTN_CLS}
      >
        {paused ? (
          <>
            <Play className="h-3.5 w-3.5" aria-hidden="true" />
            <span>继续</span>
            {pausedDelta > 0 && (
              <>
                <span
                  aria-hidden="true"
                  className="rounded bg-surface-warning-hover px-1 py-0.5 font-mono text-[10.5px] leading-none text-ink-warning tabular-nums"
                >
                  +{pausedDelta}
                </span>
                <span className="sr-only">，暂停期间新增 {pausedDelta} 条日志</span>
              </>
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
        <PopoverMenu
          align="end"
          sideOffset={6}
          className="min-w-[144px] rounded-xl border border-border-default bg-surface-elevated p-1.5 text-xs text-ink-primary shadow-popover"
          trigger={
            <button
              type="button"
              aria-label="更多日志操作"
              className="inline-flex items-center justify-center max-lg:h-11 max-lg:w-11 lg:h-8 lg:w-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle text-ink-secondary transition-colors"
            >
              <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
            </button>
          }
        >
          <PopoverMenuItem
            disabled={count === 0}
            onSelect={onCopyVisible}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] data-[highlighted]:bg-surface-info data-[highlighted]:text-ink-info"
          >
            <Copy className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
            <span>复制可见日志</span>
          </PopoverMenuItem>
          <PopoverMenuItem
            disabled={count === 0}
            onSelect={onExportLogs}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] data-[highlighted]:bg-surface-info data-[highlighted]:text-ink-info"
          >
            <Download className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
            <span>导出 .log</span>
          </PopoverMenuItem>
          <PopoverMenuSeparator className="my-1 h-px bg-border-subtle" />
          <PopoverMenuItem
            variant="danger"
            onSelect={onClearBuffer}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 max-lg:min-h-[44px] text-ink-danger data-[highlighted]:bg-surface-danger"
          >
            <Eraser className="h-3.5 w-3.5" aria-hidden="true" />
            <span>清空缓冲</span>
          </PopoverMenuItem>
        </PopoverMenu>
      </div>
    </div>
  );
}
