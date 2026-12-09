import type { ReactNode } from 'react';
import { ChevronRight, Folder } from 'lucide-react';
import { btnGhostCls } from '../UiPrimitives';
import type { CloudTreeBreadcrumb } from './useCloudTreeBrowser';

export interface CloudDirTreeNode {
  id: string;
  name: string;
  is_dir: boolean;
}

export function CloudTreeBreadcrumbs({
  breadcrumbs,
  onNavigate,
  className = 'flex flex-wrap items-center gap-1 text-xs pb-2 border-b border-slate-200 dark:border-zinc-800',
}: {
  breadcrumbs: CloudTreeBreadcrumb[];
  onNavigate: (crumb: CloudTreeBreadcrumb) => void;
  className?: string;
}) {
  return (
    <div className={className}>
      {breadcrumbs.map((b, idx) => (
        <span key={b.id} className="inline-flex items-center gap-1">
          {idx > 0 && <ChevronRight className="h-3.5 w-3.5 text-ink-muted" />}
          <button
            type="button"
            onClick={() => onNavigate(b)}
            className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
          >
            {b.name}
          </button>
        </span>
      ))}
    </div>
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

interface CloudDirTreeListProps<TNode extends CloudDirTreeNode>
  extends CloudDirTreeBaseProps<TNode> {
  variant?: 'list';
  isItemSelected?: (item: TNode) => boolean;
  onToggleSelect?: (item: TNode) => void;
  onEnterDir: (item: TNode) => void;
  enterLabel?: string;
  listClassName?: string;
}

interface CloudDirTreeTableProps<TNode extends CloudDirTreeNode>
  extends CloudDirTreeBaseProps<TNode> {
  variant: 'table';
  colSpan: number;
  tableHead: ReactNode;
  renderRow: (item: TNode) => ReactNode;
  scrollContainerClassName?: string;
}

export type CloudDirTreeProps<TNode extends CloudDirTreeNode> =
  | CloudDirTreeListProps<TNode>
  | CloudDirTreeTableProps<TNode>;

export function CloudDirTree<TNode extends CloudDirTreeNode>(
  props: CloudDirTreeProps<TNode>
) {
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
        <div className={scrollContainerClassName}>
          <table className="w-full border-collapse">
            <thead>{tableHead}</thead>
            <tbody>
              {loading ? (
                <tr>
                  <td colSpan={colSpan} className="py-12 text-center text-xs text-ink-muted">
                    {loadingText}
                  </td>
                </tr>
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
          </table>
        </div>
      </>
    );
  }

  const {
    isItemSelected,
    onToggleSelect,
    onEnterDir,
    enterLabel = '进入下级',
    listClassName = 'max-h-80 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800',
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
          <div className="py-8 text-center text-xs text-ink-muted">{loadingText}</div>
        ) : items.length === 0 ? (
          <div className="py-8 text-center text-xs text-ink-muted">{emptyText}</div>
        ) : (
          items.map((dir) => {
            const checked = isItemSelected ? isItemSelected(dir) : false;
            return (
              <div
                key={dir.id}
                className="flex items-center justify-between py-2 px-1 hover:bg-slate-50 dark:hover:bg-zinc-800/50"
              >
                {onToggleSelect ? (
                  <label className="flex items-center gap-2.5 cursor-pointer min-w-0">
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => onToggleSelect(dir)}
                      className="h-3.5 w-3.5 rounded border-slate-300 text-blue-600"
                    />
                    <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                    <span className="text-[13px] truncate">{dir.name}</span>
                  </label>
                ) : (
                  <div className="flex items-center gap-2.5 min-w-0">
                    <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                    <span className="text-[13px] truncate">{dir.name}</span>
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => onEnterDir(dir)}
                  className={btnGhostCls}
                >
                  {enterLabel} <ChevronRight className="h-3.5 w-3.5" />
                </button>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
