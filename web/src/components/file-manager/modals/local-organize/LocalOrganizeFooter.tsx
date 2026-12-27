import { Loader2, RefreshCw, Trash2 } from 'lucide-react';
import { btnDangerToolbarCls, btnSecondaryCls } from '../../../ui/styles';

export function LocalOrganizeFooter({
  rootPath,
  loading,
  executing,
  totalFound,
  canExecute,
  onClose,
  onPreview,
  onExecute,
}: {
  rootPath: string;
  loading: boolean;
  executing: boolean;
  totalFound: number;
  canExecute: boolean;
  onClose: () => void;
  onPreview: () => void;
  onExecute: () => void;
}) {
  return (
    <div className="flex flex-wrap w-full items-center justify-between gap-2">
      <span className="text-xs font-mono text-ink-muted truncate">扫描目录：{rootPath}</span>
      <div className="flex flex-wrap items-center gap-2 shrink-0">
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          {executing ? '后台运行并关闭' : '关闭'}
        </button>
        <button
          type="button"
          disabled={loading || executing}
          onClick={onPreview}
          className={btnSecondaryCls}
        >
          {loading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          重新预演
        </button>
        <button
          type="button"
          disabled={!canExecute}
          onClick={onExecute}
          className={btnDangerToolbarCls}
        >
          {executing ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          确认清理 ({totalFound})
        </button>
      </div>
    </div>
  );
}
