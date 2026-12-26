import { FolderPlus, Loader2, RefreshCw } from 'lucide-react';
import { AlertBanner } from '../../ui/AlertBanner';
import { Skeleton } from '../../ui/Status';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import {
  useFilePaneMeta,
  useFilePaneNavigation,
  useFilePaneSearch,
} from '../context/filePaneContext';
import { getEmptyStateMessage, getTableColSpan, type TableDisplayState } from './tableHelpers';

interface TableDesktopStatesProps {
  displayState: Exclude<TableDisplayState, 'rows'>;
}

export function TableDesktopStates({ displayState }: TableDesktopStatesProps) {
  const { compact, activeMedium, onOpenAddRoot } = useFilePaneMeta();
  const { initializingRoot, handleInitMissingRoot, refreshCurrent } = useFilePaneNavigation();
  const { searchInput } = useFilePaneSearch();
  const colSpan = getTableColSpan(compact);

  if (displayState === 'loading') {
    return (
      <>
        {[0, 1, 2, 3, 4].map((idx) => (
          <tr key={`skel-${idx}`} aria-hidden={idx > 0 || undefined}>
            <td className="px-3 py-2.5">
              {idx === 0 && (
                <span className="sr-only" role="status" aria-live="polite">
                  正在加载目录列表
                </span>
              )}
              <Skeleton className="h-3.5 w-3.5 rounded" />
            </td>
            <td className="px-2 py-2.5">
              <div className="flex items-center gap-2">
                <Skeleton className="h-4 w-4 rounded shrink-0" />
                <Skeleton className={`h-3.5 ${idx % 2 === 0 ? 'w-48' : 'w-36'}`} />
              </div>
            </td>
            <td className="px-3 py-2.5">
              <Skeleton className="h-3 w-12 ml-auto" />
            </td>
            {!compact && (
              <td className="px-4 py-2.5">
                <Skeleton className="h-3 w-24 mx-auto" />
              </td>
            )}
            <td className="px-3 py-2.5">
              <Skeleton className="h-5 w-28 mx-auto rounded-md" />
            </td>
          </tr>
        ))}
      </>
    );
  }

  if (displayState === 'missing-root' && activeMedium) {
    return (
      <tr>
        <td colSpan={colSpan} className="py-12 px-4 text-center">
          <div className="mx-auto max-w-md space-y-3">
            <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-surface-warning border border-border-warning text-ink-warning">
              <FolderPlus className="h-5 w-5" aria-hidden="true" />
            </div>
            <div className="space-y-1">
              <div className="text-sm font-semibold text-ink-primary">本地目录尚未创建</div>
              <p className="text-xs text-ink-muted leading-relaxed">
                当前根目录{' '}
                <code className="rounded bg-surface-subtle border border-border-subtle px-1.5 py-0.5 font-mono text-[11px] text-ink-secondary">
                  {activeMedium.root_path}
                </code>{' '}
                在磁盘上不存在。您可以立即初始化该目录，或选择添加其他本地目录。
              </p>
            </div>
            <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
              <button
                type="button"
                disabled={initializingRoot}
                onClick={() => void handleInitMissingRoot()}
                className={`${btnPrimaryCls} h-8 text-xs`}
              >
                {initializingRoot ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                {initializingRoot ? '正在创建...' : '初始化并创建目录'}
              </button>
              {onOpenAddRoot && (
                <button
                  type="button"
                  onClick={onOpenAddRoot}
                  className={`${btnSecondaryCls} h-8 text-xs`}
                >
                  选择其他本地目录
                </button>
              )}
            </div>
          </div>
        </td>
      </tr>
    );
  }

  if (displayState === 'error') {
    return (
      <tr>
        <td colSpan={colSpan} className="py-12 px-4">
          <AlertBanner
            variant="danger"
            className="mx-auto max-w-md text-left"
            action={
              <button
                type="button"
                onClick={() => void refreshCurrent(false)}
                className={`${btnSecondaryCls} h-7 text-xs`}
              >
                <RefreshCw className="h-3 w-3" aria-hidden="true" />
                重新加载
              </button>
            }
          >
            目录列表加载失败，请检查权限或目录状态后重试。
          </AlertBanner>
        </td>
      </tr>
    );
  }

  return (
    <tr>
      <td colSpan={colSpan} className="py-14 text-center text-xs text-ink-muted">
        {getEmptyStateMessage(searchInput, 'desktop')}
      </td>
    </tr>
  );
}
