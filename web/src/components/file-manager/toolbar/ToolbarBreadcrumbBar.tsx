import React from 'react';
import { ChevronRight, CornerLeftUp, RefreshCw } from 'lucide-react';
import type { FmListResp } from '../../../types';
import { FieldInput } from '../../UiPrimitives';
import { inputCompactCls } from '../../ui/styles';
import { buildBreadcrumbTargetKey } from './toolbarHelpers';

interface ToolbarBreadcrumbBarProps {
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
    <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-b border-border-subtle bg-surface-card">
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        <button
          type="button"
          disabled={!listing || listing.breadcrumbs.length <= 1 || loading}
          onClick={onGoParent}
          title="返回上一级"
          aria-label="返回上一级"
          className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded-md border border-border-default text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-40 shrink-0 transition-colors"
        >
          <CornerLeftUp className="h-3.5 w-3.5" aria-hidden="true" />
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
            <FieldInput
              value={pathDraft}
              onChange={(e) => onPathDraftChange(e.target.value)}
              aria-label="输入目录路径"
              autoFocus
              onBlur={() => onEditingPathChange(false)}
              className={`${inputCompactCls} flex-1 font-mono focus-visible:border-ink-success`}
            />
          </form>
        ) : (
          <div className="flex items-center flex-wrap gap-0.5 text-xs min-w-0 overflow-hidden">
            {(listing?.breadcrumbs || []).map((b, idx, arr) => {
              const bcKey = buildBreadcrumbTargetKey(b);
              const isDropOver = dropTargetKey === bcKey;
              return (
                <React.Fragment key={`${b.id}-${idx}`}>
                  {idx > 0 && (
                    <ChevronRight
                      className="h-3 w-3 text-ink-subtle/60 shrink-0"
                      aria-hidden="true"
                    />
                  )}
                  <button
                    type="button"
                    onClick={() => onSelectBreadcrumb(b.path, b.id)}
                    onDragOver={(e) => onDragOverBreadcrumb(e, bcKey, b.path, b.id)}
                    onDragLeave={() => onDragLeaveBreadcrumb(bcKey)}
                    onDrop={(e) => onDropBreadcrumb(e, b.path, b.id)}
                    className={`inline-flex items-center justify-center rounded px-2 lg:px-1.5 py-2.5 lg:py-0.5 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 truncate max-w-[180px] transition-colors ${
                      isDropOver
                        ? 'ring-2 ring-emerald-500/50 bg-surface-success text-ink-success font-semibold'
                        : idx === arr.length - 1
                          ? 'font-semibold text-ink-primary bg-surface-subtle'
                          : 'text-ink-muted hover:text-ink-primary hover:bg-surface-subtle/60'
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
            className="h-11 lg:h-7 px-2.5 lg:px-2 rounded-md text-xs lg:text-[11px] text-ink-muted hover:text-ink-primary hover:bg-surface-subtle transition-colors"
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
          className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded-md border border-border-default text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${loading ? 'animate-spin text-ink-success' : ''}`}
            aria-hidden="true"
          />
        </button>
      </div>
    </div>
  );
}
