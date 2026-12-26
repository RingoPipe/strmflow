import { ScrollableTable } from '../../ui/ScrollableTable';
import { SkeletonTableRows } from '../../ui/Status';
import { CloudTreeBreadcrumbs } from './CloudTreeBreadcrumbs';
import {
  DEFAULT_EMPTY_TEXT,
  DEFAULT_LOADING_TEXT,
  DEFAULT_SCROLL_CONTAINER_CLASS_NAME,
  DEFAULT_TABLE_LABEL,
  type CloudDirTreeNode,
  type CloudDirTreeTableProps,
} from './types';

export function CloudDirTreeTableView<TNode extends CloudDirTreeNode>({
  breadcrumbs,
  onNavigateBreadcrumb,
  items,
  loading = false,
  loadingText = DEFAULT_LOADING_TEXT,
  emptyText = DEFAULT_EMPTY_TEXT,
  hideBreadcrumbs = false,
  breadcrumbClassName,
  colSpan,
  tableLabel = DEFAULT_TABLE_LABEL,
  tableHead,
  renderRow,
  scrollContainerClassName = DEFAULT_SCROLL_CONTAINER_CLASS_NAME,
}: CloudDirTreeTableProps<TNode>) {
  return (
    <>
      {!hideBreadcrumbs && (
        <CloudTreeBreadcrumbs
          breadcrumbs={breadcrumbs}
          onNavigate={onNavigateBreadcrumb}
          className={breadcrumbClassName}
        />
      )}
      <ScrollableTable label={tableLabel} className={scrollContainerClassName}>
        <thead>{tableHead}</thead>
        <tbody aria-busy={loading || undefined}>
          {loading ? (
            <SkeletonTableRows cols={colSpan} rows={5} label={loadingText} />
          ) : items.length === 0 ? (
            <tr>
              <td colSpan={colSpan} className="py-12 text-center text-xs text-ink-muted">
                {emptyText}
              </td>
            </tr>
          ) : (
            items.map((item) => renderRow(item))
          )}
        </tbody>
      </ScrollableTable>
    </>
  );
}
