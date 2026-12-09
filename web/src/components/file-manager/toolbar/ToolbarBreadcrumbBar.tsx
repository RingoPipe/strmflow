import React from 'react';
import { ChevronRight, CornerLeftUp, RefreshCw } from 'lucide-react';
import type { FmListResp } from '../../../types';
import { buildBreadcrumbTargetKey } from './toolbarHelpers';

export interface ToolbarBreadcrumbBarProps {
  isGdrive: boolean;
  listing: FmListResp | null;
  loading: boolean;
  editingPath: boolean;
  pathDraft: string;
  dropTargetKey: string | null;
  onGoParent: () => void;
  onEditingPathChange: (editing: boolean) => void;
  onToggleEditingPath: () => void;
  onPathDraftChange: (value: string) => void;
  onSubmitPath: (trimmedPath: string) => void;
  onSelectBreadcrumb: (path: string, folderId: string) => void;
  onDragOverBreadcrumb: (
    e: React.DragEvent,
    targetKey: string,
    path: string,
    folderId: string
  ) => void;
  onDragLeaveBreadcrumb: (targetKey: string) => void;
  onDropBreadcrumb: (e: React.DragEvent, path: string, folderId: string) => void;
  onRefresh: () => void;
}

export function ToolbarBreadcrumbBar({
  isGdrive,
  listing,
  loading,
  editingPath,
  pathDraft,
  dropTargetKey,
  onGoParent,
  onEditingPathChange,
  onToggleEditingPath,
  onPathDraftChange,
  onSubmitPath,
  onSelectBreadcrumb,
  onDragOverBreadcrumb,
  onDragLeaveBreadcrumb,
  onDropBreadcrumb,
  onRefresh,
}: ToolbarBreadcrumbBarProps) {
  return (
    <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-b border-slate-100 dark:border-zinc-800/80 bg-white dark:bg-zinc-900">
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        <button
          type="button"
          disabled={!listing || listing.breadcrumbs.length <= 1 || loading}
          onClick={onGoParent}
          title="返回上一级"
          aria-label="返回上一级"
          className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-40 shrink-0"
        >
          <CornerLeftUp className="h-3.5 w-3.5" />
        </button>

        {editingPath && !isGdrive ? (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              onEditingPathChange(false);
              const trimmed = pathDraft.trim();
              if (trimmed) {
                onSubmitPath(trimmed);
              }
            }}
            className="flex items-center gap-1.5 flex-1 min-w-0"
          >
            <input
              value={pathDraft}
              onChange={(e) => onPathDraftChange(e.target.value)}
              aria-label="输入目录路径"
              autoFocus
              onBlur={() => onEditingPathChange(false)}
              className="flex-1 h-11 lg:h-7 rounded border border-blue-400 bg-white dark:bg-zinc-950 px-2 text-xs font-mono text-slate-800 dark:text-zinc-100 focus-visible:outline-none focus-visible:border-blue-600 dark:focus-visible:border-blue-500 focus-visible:ring-2 focus-visible:ring-blue-500/40"
            />
          </form>
        ) : (
          <div className="flex items-center flex-wrap gap-0.5 text-xs min-w-0 overflow-hidden">
            {(listing?.breadcrumbs || []).map((b, idx, arr) => {
              const bcKey = buildBreadcrumbTargetKey(b);
              const isDropOver = dropTargetKey === bcKey;
              return (
                <React.Fragment key={`${b.id}-${idx}`}>
                  {idx > 0 && <ChevronRight className="h-3 w-3 text-ink-muted shrink-0" />}
                  <button
                    type="button"
                    onClick={() => onSelectBreadcrumb(b.path, b.id)}
                    onDragOver={(e) => onDragOverBreadcrumb(e, bcKey, b.path, b.id)}
                    onDragLeave={() => onDragLeaveBreadcrumb(bcKey)}
                    onDrop={(e) => onDropBreadcrumb(e, b.path, b.id)}
                    className={`inline-flex items-center justify-center rounded px-2 lg:px-1.5 py-2.5 lg:py-0.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 truncate max-w-[180px] transition-all ${
                      isDropOver
                        ? 'ring-2 ring-blue-500 bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-300 font-semibold'
                        : idx === arr.length - 1
                          ? 'font-semibold text-slate-800 dark:text-zinc-100 bg-slate-100 dark:bg-zinc-800'
                          : 'text-ink-muted hover:text-blue-600 dark:hover:text-blue-400 hover:bg-slate-50 dark:hover:bg-zinc-800/60'
                    }`}
                    title={b.path}
                  >
                    {b.name}
                  </button>
                </React.Fragment>
              );
            })}
          </div>
        )}
      </div>

      <div className="flex items-center gap-1 shrink-0">
        {!isGdrive && (
          <button
            type="button"
            onClick={onToggleEditingPath}
            title="手动输入路径跳转"
            className="h-11 lg:h-7 px-2.5 lg:px-2 rounded text-xs lg:text-[11px] text-ink-muted hover:text-blue-600 hover:bg-slate-50 dark:hover:bg-zinc-800"
          >
            跳转路径
          </button>
        )}
        <button
          type="button"
          disabled={loading}
          onClick={onRefresh}
          title="刷新当前列表"
          aria-label="刷新当前列表"
          className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin text-blue-500' : ''}`} />
        </button>
      </div>
    </div>
  );
}
