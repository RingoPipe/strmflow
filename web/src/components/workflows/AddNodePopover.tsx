import { Plus } from 'lucide-react';
import { btnSecondaryCls } from '../ui/styles';
import { AddNodeCatalogMenu } from './add-node-popover/AddNodeCatalogMenu';
import { AddNodeSearchInput } from './add-node-popover/AddNodeSearchInput';
import { useAddNodePopoverState } from './add-node-popover/useAddNodePopoverState';

export function AddNodePopover({ onAddNode }: { onAddNode: (kind: string) => void }) {
  const {
    open,
    query,
    setQuery,
    alignLeft,
    menuId,
    wrapperRef,
    triggerRef,
    searchRef,
    popoverRef,
    filteredGroups,
    toggleOpen,
    closeAndReturnFocus,
    handleWrapperBlur,
    handleMenuKeyDown,
  } = useAddNodePopoverState();

  return (
    <div ref={wrapperRef} className="relative" onBlur={handleWrapperBlur}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={toggleOpen}
        className={
          open
            ? `${btnSecondaryCls} !border-ink-primary !bg-surface-subtle !text-ink-primary`
            : btnSecondaryCls
        }
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加节点
      </button>

      {open && (
        <div
          ref={popoverRef}
          onKeyDown={handleMenuKeyDown}
          className={`absolute top-full mt-1.5 z-40 w-[308px] max-w-[calc(100vw-1rem)] sf-max-h-70vh overflow-y-auto rounded-xl border border-border-default bg-surface-elevated shadow-popover p-3 ring-1 ring-slate-900/5 dark:ring-white/10 space-y-2.5 ${
            alignLeft ? 'left-0' : 'right-0'
          }`}
        >
          <AddNodeSearchInput inputRef={searchRef} query={query} onQueryChange={setQuery} />
          <AddNodeCatalogMenu
            menuId={menuId}
            groups={filteredGroups}
            onSelectNode={(kind) => {
              onAddNode(kind);
              closeAndReturnFocus(true);
            }}
          />
        </div>
      )}
    </div>
  );
}
