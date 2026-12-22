import type { ReactNode } from 'react';
import { ChevronRight, Folder } from 'lucide-react';
import { BreadcrumbNav } from '../ui/BreadcrumbNav';
import { PathDisplay } from '../ui/PathDisplay';
import { ScrollableTable } from '../ui/ScrollableTable';
import { SkeletonListRows, SkeletonTableRows } from '../ui/Status';
import { btnGhostCls, compactTargetCls } from '../ui/styles';
import type { CloudTreeBreadcrumb } from './useCloudTreeBrowser';

export interface CloudDirTreeNode {
  id: string;
  name: string;
  is_dir: boolean;
}

export function CloudTreeBreadcrumbs({
  breadcrumbs,
  onNavigate,
  className = 'flex flex-wrap items-center gap-1 text-xs pb-2 border-b border-border-default',
}: {
  breadcrumbs: CloudTreeBreadcrumb[];
  onNavigate: (crumb: CloudTreeBreadcrumb) => void;
  className?: string;
}) {
  return (
    <BreadcrumbNav
      className={className}
      buttonClassName={`${compactTargetCls} px-1 text-ink-info hover:underline font-medium`}
      items={breadcrumbs.map((b) => ({
        key: b.id,
        label: b.name,
        onClick: () => onNavigate(b),
      }))}
    />
  );
}

interface CloudDirTreeBaseProps<TNode extends CloudDirTreeNode> {
  breadcrumbs: CloudTreeBreadcrumb[];
  onNavigateBreadcrumb: (crumb: CloudTreeBreadcrumb) => void;
  items: TNode[];
  loading?: boolean;
  loadingText?: string;
  emptyText?: string;
  hideBreadcrumbs?: boolean;
  breadcrumbClassName?: string;
}

interface CloudDirTreeListProps<
  TNode extends CloudDirTreeNode,
> extends CloudDirTreeBaseProps<TNode> {
  variant?: 'list';
  isItemSelected?: (item: TNode) => boolean;
  onToggleSelect?: (item: TNode) => void;
  onEnterDir: (item: TNode) => void;
  enterLabel?: string;
  listClassName?: string;
}

interface CloudDirTreeTableProps<
  TNode extends CloudDirTreeNode,
> extends CloudDirTreeBaseProps<TNode> {
  variant: 'table';
  colSpan: number;
  tableLabel?: string;
  tableHead: ReactNode;
  renderRow: (item: TNode) => ReactNode;
  scrollContainerClassName?: string;
}

type CloudDirTreeProps<TNode extends CloudDirTreeNode> =
  CloudDirTreeListProps<TNode> | CloudDirTreeTableProps<TNode>;

export function CloudDirTree<TNode extends CloudDirTreeNode>(props: CloudDirTreeProps<TNode>) {
  const {
    breadcrumbs,
    onNavigateBreadcrumb,
    items,
    loading = false,
    loadingText = '加载中...',
    emptyText = '当前目录无子文件夹',
    hideBreadcrumbs = false,
    breadcrumbClassName,
  } = props;

  if (props.variant === 'table') {
    const {
      colSpan,
      tableLabel = '云端目录树',
      tableHead,
      renderRow,
      scrollContainerClassName = 'h-[calc(100vh-210px)] min-h-[420px] overflow-y-auto',
    } = props;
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
          <tbody>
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

  const {
    isItemSelected,
    onToggleSelect,
    onEnterDir,
    enterLabel = '进入下级',
    listClassName = 'max-h-80 overflow-y-auto divide-y divide-border-subtle',
  } = props;

  return (
    <div className="space-y-2">
      {!hideBreadcrumbs && (
        <CloudTreeBreadcrumbs
          breadcrumbs={breadcrumbs}
          onNavigate={onNavigateBreadcrumb}
          className={breadcrumbClassName}
        />
      )}
      <div className={listClassName}>
        {loading ? (
          <SkeletonListRows rows={5} label={loadingText} />
        ) : items.length === 0 ? (
          <div className="py-8 text-center text-xs text-ink-muted">{emptyText}</div>
        ) : (
          items.map((dir) => {
            const checked = isItemSelected ? isItemSelected(dir) : false;
            return (
              <div
                key={dir.id}
                className="flex items-center justify-between gap-2 py-2 px-1 hover:bg-surface-subtle/50"
              >
                {onToggleSelect ? (
                  <div className="flex items-center gap-2.5 min-w-0 flex-1">
                    <input
                      type="checkbox"
                      checked={checked}
                      aria-label={`选择 ${dir.name}`}
                      onChange={() => onToggleSelect(dir)}
                      className="h-3.5 w-3.5 shrink-0 cursor-pointer rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
                    />
                    <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />
                    <div className="min-w-0 flex-1">
                      <PathDisplay
                        value={dir.name}
                        mono={false}
                        className="text-[13px] text-ink-primary"
                      />
                    </div>
                  </div>
                ) : (
                  <div className="flex items-center gap-2.5 min-w-0 flex-1">
                    <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />
                    <div className="min-w-0 flex-1">
                      <PathDisplay
                        value={dir.name}
                        mono={false}
                        className="text-[13px] text-ink-primary"
                      />
                    </div>
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => onEnterDir(dir)}
                  aria-label={`${enterLabel} ${dir.name}`}
                  className={`${btnGhostCls} shrink-0`}
                >
                  {enterLabel} <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
