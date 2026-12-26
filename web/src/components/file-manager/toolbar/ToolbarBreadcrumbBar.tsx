import { useRef } from 'react';
import { CornerLeftUp, RefreshCw } from 'lucide-react';
import { BreadcrumbNav } from '../../ui/BreadcrumbNav';
import { FieldInput } from '../../ui/FormControls';
import { inputCompactCls } from '../../ui/styles';
import { useFilePaneDnd, useFilePaneMeta, useFilePaneNavigation } from '../context/filePaneContext';
import { buildBreadcrumbTargetKey } from './toolbarHelpers';

export function ToolbarBreadcrumbBar() {
  const { paneLabel, isGdrive, activeMedium } = useFilePaneMeta();
  const {
    listing,
    loading,
    editingPath,
    setEditingPath,
    pathDraft,
    setPathDraft,
    loadDirectory,
    refreshCurrent,
    handleGoParent,
  } = useFilePaneNavigation();
  const { dropHighlight, setDropHighlight, handleDragOverTarget, handleDropOnTarget } =
    useFilePaneDnd();
  const dropTargetKey = dropHighlight?.targetKey ?? null;
  const pathJumpBtnRef = useRef<HTMLButtonElement | null>(null);

  return (
    <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-b border-border-subtle bg-surface-card">
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        <button
          type="button"
          disabled={!listing || listing.breadcrumbs.length <= 1 || loading}
          onClick={handleGoParent}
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
              setEditingPath(false);
              const trimmed = pathDraft.trim();
              if (trimmed && activeMedium) {
                void loadDirectory(activeMedium, { path: trimmed });
              }
            }}
            className="flex items-center gap-1.5 flex-1 min-w-0"
          >
            <FieldInput
              value={pathDraft}
              onChange={(e) => setPathDraft(e.target.value)}
              aria-label="输入目录路径"
              autoFocus
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault();
                  e.stopPropagation();
                  setPathDraft(listing?.current_path || '');
                  setEditingPath(false);
                  pathJumpBtnRef.current?.focus();
                }
              }}
              onBlur={() => setEditingPath(false)}
              className={`${inputCompactCls} flex-1 font-mono focus-visible:border-ink-success`}
            />
          </form>
        ) : (
          <BreadcrumbNav
            aria-label={paneLabel?.trim() ? `${paneLabel.trim()} 目录路径` : '目录路径'}
            className="min-w-0 overflow-hidden"
            listClassName="flex items-center flex-wrap gap-0.5 text-xs list-none m-0 p-0"
            itemClassName="inline-flex items-center gap-0.5 min-w-0"
            separatorClassName="h-3 w-3 text-ink-subtle/60 shrink-0"
            items={(listing?.breadcrumbs || []).map((b, idx, arr) => {
              const bcKey = buildBreadcrumbTargetKey(b);
              const isDropOver = dropTargetKey === bcKey;
              return {
                key: `${b.id}-${idx}`,
                label: b.name,
                title: b.path,
                onClick: () => {
                  if (activeMedium) {
                    void loadDirectory(activeMedium, { path: b.path, folderId: b.id });
                  }
                },
                onDragOver: (e) => handleDragOverTarget(e, bcKey, b.path, b.id),
                onDragLeave: () =>
                  setDropHighlight((cur) => (cur?.targetKey === bcKey ? null : cur)),
                onDrop: (e) => handleDropOnTarget(e, b.path, b.id),
                className: `inline-flex items-center justify-center rounded px-2 lg:px-1.5 py-2.5 lg:py-0.5 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 truncate max-w-[180px] transition-colors ${
                  isDropOver
                    ? 'ring-2 ring-emerald-500/50 bg-surface-success text-ink-success font-semibold'
                    : idx === arr.length - 1
                      ? 'font-semibold text-ink-primary bg-surface-subtle'
                      : 'text-ink-muted hover:text-ink-primary hover:bg-surface-subtle/60'
                }`,
              };
            })}
          />
        )}
      </div>

      <div className="flex items-center gap-1 shrink-0">
        {!isGdrive && (
          <button
            ref={pathJumpBtnRef}
            type="button"
            aria-expanded={editingPath}
            onMouseDown={(e) => {
              if (editingPath) {
                e.preventDefault();
              }
            }}
            onClick={() => {
              setPathDraft(listing?.current_path || '');
              setEditingPath((v) => !v);
            }}
            title="手动输入路径跳转"
            className="h-11 lg:h-7 px-2.5 lg:px-2 rounded-md text-xs lg:text-[11px] text-ink-muted hover:text-ink-primary hover:bg-surface-subtle transition-colors"
          >
            跳转路径
          </button>
        )}
        <button
          type="button"
          disabled={loading}
          onClick={() => void refreshCurrent(false)}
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
