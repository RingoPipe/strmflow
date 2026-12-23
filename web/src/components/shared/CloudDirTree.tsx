import { CloudDirTreeListView } from './cloud-dir-tree/CloudDirTreeListView';
import { CloudDirTreeTableView } from './cloud-dir-tree/CloudDirTreeTableView';
import type { CloudDirTreeNode, CloudDirTreeProps } from './cloud-dir-tree/types';

export type { CloudDirTreeNode };
export { CloudTreeBreadcrumbs } from './cloud-dir-tree/CloudTreeBreadcrumbs';

export function CloudDirTree<TNode extends CloudDirTreeNode>(props: CloudDirTreeProps<TNode>) {
  if (props.variant === 'table') {
    return <CloudDirTreeTableView {...props} />;
  }
  return <CloudDirTreeListView {...props} />;
}
