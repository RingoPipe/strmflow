import type { RefObject } from 'react';
import type { Virtualizer } from '@tanstack/react-virtual';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { logLevelBadgeClass } from './logsCenterHelpers';

interface LiveLogsStreamProps {
  headingId: string;
  filteredLogs: DisplayLogEvent[];
  paused: boolean;
  scrollContainerRef: RefObject<HTMLDivElement>;
  rowVirtualizer: Virtualizer<HTMLDivElement, Element>;
  onScroll: () => void;
  activeScope?: string;
  onSelectScope?: (scope: string) => void;
}

export function LiveLogsStream({
  headingId,
  filteredLogs,
  paused,
  scrollContainerRef,
  rowVirtualizer,
  onScroll,
  activeScope = 'ALL',
  onSelectScope,
}: LiveLogsStreamProps) {
  const virtualItems = rowVirtualizer.getVirtualItems();

  return (
    <section aria-labelledby={headingId} className="flex-1 min-h-0 flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <h2
            id={headingId}
            className="text-[13.5px] font-semibold leading-snug tracking-tight text-ink-primary"
          >
            实时日志流
          </h2>
          <span className="inline-flex items-center rounded-full bg-surface-subtle border border-border-subtle px-2 py-0.5 font-mono text-[11px] leading-none text-ink-secondary tabular-nums">
            {filteredLogs.length}
          </span>
        </div>
      </div>
      <ScrollableRegion
        ref={scrollContainerRef}
        onScroll={onScroll}
        role="log"
        aria-live={paused ? 'off' : 'polite'}
        aria-relevant="additions"
        label="实时运行日志"
        className="flex-1 min-h-[240px] overflow-y-auto rounded-xl border border-border-default bg-surface-terminal p-2.5 sm:p-4 font-mono text-xs"
      >
        {filteredLogs.length === 0 ? (
          <div className="py-16 text-center text-ink-muted">暂无日志</div>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {virtualItems.map((virtualRow) => {
              const l = filteredLogs[virtualRow.index];
              if (!l) return null;
              return (
                <div
                  key={virtualRow.key}
                  data-index={virtualRow.index}
                  ref={rowVirtualizer.measureElement}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    transform: `translateY(${virtualRow.start}px)`,
                  }}
                  className="flex flex-col sm:flex-row sm:items-start gap-1 sm:gap-2.5 px-2 py-2 sm:py-0.5 rounded-md border-b border-border-subtle sm:border-b-0 leading-relaxed text-slate-700 dark:text-[#d6dce6] hover:bg-black/[0.03] dark:hover:bg-white/[0.035]"
                >
                  <div className="flex items-center gap-1.5 sm:contents min-w-0">
                    <span className="shrink-0 text-[11px] sm:text-xs text-slate-600 dark:text-slate-400 tabular-nums select-none">
                      {l.formattedTime}
                    </span>
                    <span
                      className={`shrink-0 rounded px-1.5 py-0.5 sm:py-0 font-medium text-[10.5px] sm:text-[11.5px] leading-tight ${logLevelBadgeClass(
                        l.level
                      )}`}
                    >
                      [{l.level}]
                    </span>
                    {onSelectScope ? (
                      <button
                        type="button"
                        onClick={() => onSelectScope(l.scope)}
                        aria-pressed={activeScope === l.scope}
                        title={
                          activeScope === l.scope
                            ? `点击取消按模块 ${l.scope} 筛选`
                            : `点击按模块 ${l.scope} 筛选`
                        }
                        className={`truncate sm:shrink-0 rounded px-1 -mx-1 text-left text-[11px] sm:text-xs transition-colors ${
                          activeScope === l.scope
                            ? 'bg-emerald-500/15 text-emerald-800 dark:bg-emerald-400/20 dark:text-emerald-200 font-semibold'
                            : 'text-emerald-700 dark:text-emerald-300 hover:bg-emerald-500/10 dark:hover:bg-emerald-400/15'
                        }`}
                      >
                        [{l.scope}]
                      </button>
                    ) : (
                      <span className="truncate sm:shrink-0 text-[11px] sm:text-xs text-emerald-700 dark:text-emerald-300">
                        [{l.scope}]
                      </span>
                    )}
                  </div>
                  <span className="break-words [overflow-wrap:anywhere] text-[12.5px] sm:text-xs leading-[1.6] text-slate-800 dark:text-[#d6dce6] sm:min-w-0 sm:flex-1">
                    {l.message}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </ScrollableRegion>
    </section>
  );
}
