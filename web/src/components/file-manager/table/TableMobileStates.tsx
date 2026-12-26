import { FolderPlus, RefreshCw } from 'lucide-react';
import { AlertBanner } from '../../ui/AlertBanner';
import { Skeleton } from '../../ui/Status';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import {
  useFilePaneMeta,
  useFilePaneNavigation,
  useFilePaneSearch,
} from '../context/filePaneContext';
import { getEmptyStateMessage, type TableDisplayState } from './tableHelpers';

interface TableMobileStatesProps {
  displayState: Exclude<TableDisplayState, 'rows'>;
}

export function TableMobileStates({ displayState }: TableMobileStatesProps) {
  const { activeMedium, onOpenAddRoot } = useFilePaneMeta();
  const { initializingRoot, handleInitMissingRoot, refreshCurrent } = useFilePaneNavigation();
  const { searchInput } = useFilePaneSearch();

  if (displayState === 'loading') {
    return (
      <div className="p-3 space-y-2.5" role="status" aria-live="polite" aria-busy="true">
        <span className="sr-only">正在加载目录列表</span>
        {[0, 1, 2, 3].map((idx) => (
          <Skeleton key={`m-skel-${idx}`} className="h-12 w-full rounded-lg" />
        ))}
      </div>
    );
  }

  if (displayState === 'missing-root' && activeMedium) {
    return (
      <div className="py-10 px-4 text-center space-y-3">
        <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-surface-warning border border-border-warning text-ink-warning">
          <FolderPlus className="h-5 w-5" aria-hidden="true" />
        </div>
        <div className="text-sm font-semibold text-ink-primary">本地目录尚未创建</div>
        <p className="text-xs text-ink-muted leading-relaxed break-all">{activeMedium.root_path}</p>
        <div className="flex flex-wrap items-center justify-center gap-2">
          <button
            type="button"
            disabled={initializingRoot}
            onClick={() => void handleInitMissingRoot()}
            className={btnPrimaryCls}
          >
            {initializingRoot ? '正在创建...' : '初始化并创建目录'}
          </button>
          {onOpenAddRoot && (
            <button type="button" onClick={onOpenAddRoot} className={btnSecondaryCls}>
              选择其他本地目录
            </button>
          )}
        </div>
      </div>
    );
  }

  if (displayState === 'error') {
    return (
      <div className="py-10 px-4">
        <AlertBanner
          variant="danger"
          className="mx-auto max-w-md text-left"
          action={
            <button
              type="button"
              onClick={() => void refreshCurrent(false)}
              className={btnSecondaryCls}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
              重新加载
            </button>
          }
        >
          目录列表加载失败，请重试。
        </AlertBanner>
      </div>
    );
  }

  return (
    <div className="py-12 px-4 text-center text-xs text-ink-muted">
      {getEmptyStateMessage(searchInput, 'mobile')}
    </div>
  );
}
