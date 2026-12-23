import type { NodePopoverGroup } from './navigationHelpers';

interface AddNodeCatalogMenuProps {
  menuId: string;
  groups: readonly NodePopoverGroup[];
  onSelectNode: (kind: string) => void;
}

export function AddNodeCatalogMenu({ menuId, groups, onSelectNode }: AddNodeCatalogMenuProps) {
  return (
    <div id={menuId} role="menu" aria-label="添加节点菜单" className="space-y-2.5">
      {groups.length === 0 ? (
        <div className="py-4 text-center text-xs text-ink-muted">未找到匹配的节点</div>
      ) : (
        groups.map((group) => (
          <div key={group.category} role="group" aria-label={group.label}>
            <div className="px-1 mb-1.5 text-[11px] font-medium text-ink-muted">{group.label}</div>
            <div className="grid grid-cols-2 gap-1.5">
              {group.items.map((meta) => {
                const Icon = meta.icon;
                return (
                  <button
                    key={meta.kind}
                    type="button"
                    role="menuitem"
                    onClick={() => onSelectNode(meta.kind)}
                    className="flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2 py-1.5 text-left text-xs hover:border-border-strong hover:bg-surface-subtle focus-visible:border-ink-success focus-visible:bg-surface-subtle"
                  >
                    <span
                      className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded ${meta.badgeCls}`}
                    >
                      <Icon className="h-3 w-3" aria-hidden="true" />
                    </span>
                    <span className="truncate text-[11px] font-medium text-slate-800 dark:text-zinc-200">
                      {meta.label}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        ))
      )}
    </div>
  );
}
