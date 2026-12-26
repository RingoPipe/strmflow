import { useId, useMemo, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { btnSecondaryCls, inputCls } from '../../ui/styles';

const PATH_PAGE_SIZE = 100;

interface PendingDeletePathsDisclosureProps {
  summaryLabel: string;
  allPaths: string[];
}

export function PendingDeletePathsDisclosure({
  summaryLabel,
  allPaths,
}: PendingDeletePathsDisclosureProps) {
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState('');
  const [visibleLimit, setVisibleLimit] = useState(PATH_PAGE_SIZE);
  const panelId = useId();

  const normalizedQuery = query.trim().toLowerCase();
  const filteredPaths = useMemo(
    () =>
      normalizedQuery
        ? allPaths.filter((p) => p.toLowerCase().includes(normalizedQuery))
        : allPaths,
    [allPaths, normalizedQuery]
  );
  const visiblePaths = filteredPaths.slice(0, visibleLimit);
  const remainingCount = Math.max(0, filteredPaths.length - visiblePaths.length);

  return (
    <div className="text-[11px] text-ink-muted">
      <DisclosureButton
        expanded={expanded}
        controlsId={panelId}
        onClick={() => setExpanded((prev) => !prev)}
        className="inline-flex items-center gap-1 cursor-pointer hover:text-ink-primary transition-colors"
      >
        {expanded ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        )}
        <span className="tabular-nums">{summaryLabel}</span>
      </DisclosureButton>
      {expanded && (
        <div
          id={panelId}
          className="mt-1.5 rounded border border-border-default bg-surface-canvas overflow-hidden"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 border-b border-border-subtle bg-surface-subtle/60">
            <input
              type="search"
              aria-label="筛选待删路径"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setVisibleLimit(PATH_PAGE_SIZE);
              }}
              placeholder="按关键词搜索路径..."
              className={`${inputCls} max-w-xs py-1 text-[11px] font-mono`}
            />
            <span
              aria-live="polite"
              aria-atomic="true"
              className="font-mono tabular-nums text-[11px] text-ink-muted"
            >
              已显示 {visiblePaths.length} / {filteredPaths.length}
              {normalizedQuery ? `（总计 ${allPaths.length}）` : ''}
            </span>
          </div>
          <div className="max-h-44 overflow-y-auto p-2 font-mono text-[11px] space-y-0.5 text-ink-secondary">
            {visiblePaths.length === 0 ? (
              <div role="status" className="py-3 text-center text-ink-muted">
                未找到匹配的待删路径
              </div>
            ) : (
              <div role="list" aria-label="待删路径列表" className="space-y-0.5">
                {visiblePaths.map((p, idx) => (
                  <div key={idx} role="listitem" className="break-all">
                    {p}
                  </div>
                ))}
              </div>
            )}
          </div>
          {remainingCount > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 border-t border-border-subtle bg-surface-subtle/40">
              <span className="tabular-nums text-[11px] text-ink-muted">
                剩余 {remainingCount} 项未展开
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setVisibleLimit((prev) => prev + PATH_PAGE_SIZE)}
                  className={btnSecondaryCls}
                >
                  再显示 100 条
                </button>
                <button
                  type="button"
                  onClick={() => setVisibleLimit(filteredPaths.length)}
                  className={btnSecondaryCls}
                >
                  显示全部
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
