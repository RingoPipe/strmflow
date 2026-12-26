import { useRef, useState, type KeyboardEvent } from 'react';
import { AlertBanner } from '../../ui/AlertBanner';
import { SkeletonListRows } from '../../ui/Status';
import { btnSecondaryCls } from '../../ui/styles';
import { CloudDirTreeListRow } from './CloudDirTreeListRow';
import { CloudTreeBreadcrumbs } from './CloudTreeBreadcrumbs';
import {
  DEFAULT_EMPTY_TEXT,
  DEFAULT_ENTER_LABEL,
  DEFAULT_LIST_CLASS_NAME,
  DEFAULT_LOADING_TEXT,
  DEFAULT_RETRY_LABEL,
  type CloudDirTreeListProps,
  type CloudDirTreeNode,
} from './types';

export function CloudDirTreeListView<TNode extends CloudDirTreeNode>({
  breadcrumbs,
  onNavigateBreadcrumb,
  items,
  loading = false,
  loadingText = DEFAULT_LOADING_TEXT,
  emptyText = DEFAULT_EMPTY_TEXT,
  error = null,
  onRetry,
  retryLabel = DEFAULT_RETRY_LABEL,
  hideBreadcrumbs = false,
  breadcrumbClassName,
  isItemSelected,
  onToggleSelect,
  onEnterDir,
  enterLabel = DEFAULT_ENTER_LABEL,
  listClassName = DEFAULT_LIST_CLASS_NAME,
}: CloudDirTreeListProps<TNode>) {
  const [activeIndex, setActiveIndex] = useState(0);
  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);
  const safeActiveIndex = items.length > 0 ? Math.min(activeIndex, items.length - 1) : 0;

  const focusRow = (nextIndex: number) => {
    setActiveIndex(nextIndex);
    rowRefs.current[nextIndex]?.focus();
  };

  const handleRowKeyDown = (index: number, dir: TNode, e: KeyboardEvent<HTMLDivElement>) => {
    const isRowTarget = e.target === e.currentTarget;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      focusRow(Math.min(index + 1, items.length - 1));
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      focusRow(Math.max(index - 1, 0));
      return;
    }
    if (e.key === 'Home') {
      e.preventDefault();
      focusRow(0);
      return;
    }
    if (e.key === 'End') {
      e.preventDefault();
      focusRow(items.length - 1);
      return;
    }
    if (!isRowTarget) return;

    if ((e.key === 'ArrowRight' || e.key === 'Enter') && dir.is_dir) {
      e.preventDefault();
      onEnterDir(dir);
      return;
    }
    if (e.key === 'ArrowLeft' && breadcrumbs.length > 1) {
      e.preventDefault();
      onNavigateBreadcrumb(breadcrumbs[breadcrumbs.length - 2]);
      return;
    }
    if (e.key === ' ' && onToggleSelect) {
      e.preventDefault();
      onToggleSelect(dir);
    }
  };

  return (
    <div className="space-y-2">
      {!hideBreadcrumbs && (
        <CloudTreeBreadcrumbs
          breadcrumbs={breadcrumbs}
          onNavigate={onNavigateBreadcrumb}
          className={breadcrumbClassName}
        />
      )}
      <div className={listClassName} aria-busy={loading || undefined}>
        {loading ? (
          <SkeletonListRows rows={5} label={loadingText} />
        ) : error ? (
          <div className="py-3 px-1">
            <AlertBanner
              variant="danger"
              action={
                onRetry ? (
                  <button type="button" onClick={onRetry} className={btnSecondaryCls}>
                    {retryLabel}
                  </button>
                ) : undefined
              }
            >
              {error}
            </AlertBanner>
          </div>
        ) : items.length === 0 ? (
          <div role="status" className="py-8 text-center text-xs text-ink-muted">
            {emptyText}
          </div>
        ) : (
          <div
            role="tree"
            aria-label="云端目录列表"
            aria-multiselectable={Boolean(onToggleSelect) || undefined}
            className="divide-y divide-border-subtle"
          >
            {items.map((dir, index) => (
              <CloudDirTreeListRow
                key={dir.id}
                dir={dir}
                checked={isItemSelected ? isItemSelected(dir) : false}
                isActive={index === safeActiveIndex}
                enterLabel={enterLabel}
                onToggleSelect={onToggleSelect}
                onEnterDir={onEnterDir}
                onActivate={() => setActiveIndex(index)}
                onKeyDown={(e) => handleRowKeyDown(index, dir, e)}
                itemRef={(el) => {
                  rowRefs.current[index] = el;
                }}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
