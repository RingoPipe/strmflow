import type { ReactNode } from 'react';
import type { CloudTreeBreadcrumb } from '../useCloudTreeBrowser';

export interface CloudDirTreeNode {
  id: string;
  name: string;
  is_dir: boolean;
}

export interface CloudTreeBreadcrumbsProps {
  breadcrumbs: CloudTreeBreadcrumb[];
  onNavigate: (crumb: CloudTreeBreadcrumb) => void;
  className?: string;
}

export interface CloudDirTreeBaseProps<TNode extends CloudDirTreeNode> {
  breadcrumbs: CloudTreeBreadcrumb[];
  onNavigateBreadcrumb: (crumb: CloudTreeBreadcrumb) => void;
  items: TNode[];
  loading?: boolean;
  loadingText?: string;
  emptyText?: string;
  error?: string | null;
  onRetry?: () => void;
  retryLabel?: string;
  hideBreadcrumbs?: boolean;
  breadcrumbClassName?: string;
}

export interface CloudDirTreeListProps<
  TNode extends CloudDirTreeNode,
> extends CloudDirTreeBaseProps<TNode> {
  variant?: 'list';
  isItemSelected?: (item: TNode) => boolean;
  onToggleSelect?: (item: TNode) => void;
  onEnterDir: (item: TNode) => void;
  enterLabel?: string;
  listClassName?: string;
}

export interface CloudDirTreeTableProps<
  TNode extends CloudDirTreeNode,
> extends CloudDirTreeBaseProps<TNode> {
  variant: 'table';
  colSpan: number;
  tableLabel?: string;
  tableHead: ReactNode;
  renderRow: (item: TNode) => ReactNode;
  scrollContainerClassName?: string;
}

export type CloudDirTreeProps<TNode extends CloudDirTreeNode> =
  CloudDirTreeListProps<TNode> | CloudDirTreeTableProps<TNode>;

export const DEFAULT_BREADCRUMB_CLASS_NAME =
  'flex flex-wrap items-center gap-1 text-xs pb-2 border-b border-border-default';
export const DEFAULT_LOADING_TEXT = '加载中...';
export const DEFAULT_EMPTY_TEXT = '当前目录无子文件夹';
export const DEFAULT_RETRY_LABEL = '重试';
export const DEFAULT_ENTER_LABEL = '进入下级';
export const DEFAULT_TABLE_LABEL = '云端目录树';
export const DEFAULT_LIST_CLASS_NAME = 'max-h-80 overflow-y-auto divide-y divide-border-subtle';
export const DEFAULT_SCROLL_CONTAINER_CLASS_NAME =
  'h-[calc(100vh-210px)] min-h-[420px] overflow-y-auto';

export function mapBreadcrumbsToNavItems(
  breadcrumbs: CloudTreeBreadcrumb[],
  onNavigate: (crumb: CloudTreeBreadcrumb) => void
) {
  return breadcrumbs.map((crumb) => ({
    key: crumb.id,
    label: crumb.name,
    onClick: () => onNavigate(crumb),
  }));
}

export function formatDirectoryActionLabels(name: string, enterLabel: string) {
  return {
    selectAriaLabel: `选择 ${name}`,
    enterAriaLabel: `${enterLabel} ${name}`,
  };
}
