import React from 'react';
import { ChevronRight, Folder, Search, X } from 'lucide-react';
import type { FmEntry, FmListResp } from '../../../../types/filemanager';
import { AlertBanner } from '../../../ui/AlertBanner';
import { SkeletonListRows } from '../../../ui/Status';
import { inputCls } from '../../../ui/styles';

export function TargetDirBrowserView({
  listing,
  dirs,
  totalDirCount,
  searchQuery,
  loading,
  err,
  onSearchChange,
  onNavigate,
}: {
  listing: FmListResp | null;
  dirs: FmEntry[];
  totalDirCount: number;
  searchQuery: string;
  loading: boolean;
  err: string;
  onSearchChange: (value: string) => void;
  onNavigate: (path: string, folderId: string) => void;
}) {
  const trimmedQuery = searchQuery.trim();

  return (
    <>
      {listing && (
        <div className="flex flex-wrap items-center gap-1 rounded-md bg-surface-subtle/70 border border-border-default px-2.5 py-1.5 text-xs">
          {listing.breadcrumbs.map((b, i) => (
            <React.Fragment key={`${b.id}-${i}`}>
              {i > 0 && <ChevronRight className="h-3 w-3 text-ink-muted" aria-hidden="true" />}
              <button
                type="button"
                onClick={() => onNavigate(b.path, b.id)}
                className="hover:text-ink-success font-medium text-ink-secondary"
              >
                {b.name}
              </button>
            </React.Fragment>
          ))}
        </div>
      )}

      <div className="relative flex items-center">
        <Search
          className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-ink-muted"
          aria-hidden="true"
        />
        <input
          type="text"
          value={searchQuery}
          onChange={(e) => onSearchChange(e.target.value)}
          disabled={loading}
          aria-label="搜索子文件夹"
          placeholder="搜索当前目录下的子文件夹..."
          className={`${inputCls} pl-8 ${trimmedQuery ? 'pr-24' : 'pr-3'} text-xs`}
        />
        {trimmedQuery && (
          <div className="absolute right-2 flex items-center gap-1.5">
            <span className="text-[11px] font-mono text-ink-muted tabular-nums">
              {dirs.length}/{totalDirCount}
            </span>
            <button
              type="button"
              onClick={() => onSearchChange('')}
              aria-label="清空目录搜索"
              className="rounded p-0.5 text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
        )}
      </div>

      {err && (
        <AlertBanner variant="danger" compact>
          {err}
        </AlertBanner>
      )}

      <div className="rounded-lg border border-border-default h-64 overflow-y-auto divide-y divide-border-subtle">
        {loading ? (
          <SkeletonListRows rows={5} label="加载目录中..." />
        ) : totalDirCount === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">
            当前目录下没有子文件夹，可直接放到这里
          </div>
        ) : dirs.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted space-y-2">
            <div>未找到匹配「{trimmedQuery}」的子文件夹</div>
            <button
              type="button"
              onClick={() => onSearchChange('')}
              className="text-ink-info hover:underline font-medium"
            >
              清空搜索
            </button>
          </div>
        ) : (
          dirs.map((d) => (
            <button
              key={d.id}
              type="button"
              onClick={() => onNavigate(d.path, d.id)}
              className="w-full flex items-center justify-between px-3.5 py-2.5 text-left text-xs hover:bg-surface-subtle/70 transition-colors"
            >
              <span className="flex items-center gap-2 min-w-0">
                <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />
                <span className="truncate font-medium text-ink-primary">{d.name}</span>
              </span>
              <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" aria-hidden="true" />
            </button>
          ))
        )}
      </div>
    </>
  );
}
