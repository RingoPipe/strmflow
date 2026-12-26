import { SkeletonListRows } from '../../ui/Status';
import { CloudDirTreeListRow } from './CloudDirTreeListRow';
import { CloudTreeBreadcrumbs } from './CloudTreeBreadcrumbs';
import {
  DEFAULT_EMPTY_TEXT,
  DEFAULT_ENTER_LABEL,
  DEFAULT_LIST_CLASS_NAME,
  DEFAULT_LOADING_TEXT,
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
  hideBreadcrumbs = false,
  breadcrumbClassName,
  isItemSelected,
  onToggleSelect,
  onEnterDir,
  enterLabel = DEFAULT_ENTER_LABEL,
  listClassName = DEFAULT_LIST_CLASS_NAME,
}: CloudDirTreeListProps<TNode>) {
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
        ) : items.length === 0 ? (
          <div role="status" className="py-8 text-center text-xs text-ink-muted">
            {emptyText}
          </div>
        ) : (
          <div role="list" aria-label="云端目录列表" className="divide-y divide-border-subtle">
            {items.map((dir) => (
              <CloudDirTreeListRow
                key={dir.id}
                dir={dir}
                checked={isItemSelected ? isItemSelected(dir) : false}
                enterLabel={enterLabel}
                onToggleSelect={onToggleSelect}
                onEnterDir={onEnterDir}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
