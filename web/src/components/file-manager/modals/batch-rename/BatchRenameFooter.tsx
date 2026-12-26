import { Loader2, Wand2 } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../../ui/styles';

export function BatchRenameFooter({
  conflictCount,
  changedCount,
  totalCount,
  executing,
  loading,
  previewErr,
  onClose,
  requestClose,
  onExecute,
}: {
  conflictCount: number;
  changedCount: number;
  totalCount: number;
  executing: boolean;
  loading: boolean;
  previewErr: string;
  onClose: () => void;
  requestClose: () => void;
  onExecute: () => void;
}) {
  return (
    <div className="flex w-full flex-wrap items-center justify-between gap-2">
      <div className="text-xs text-ink-muted">
        {conflictCount > 0 ? (
          <span className="text-ink-danger font-medium">
            发现 {conflictCount} 处名称冲突，请调整规则后再执行
          </span>
        ) : (
          <span>
            将修改 <strong className="text-ink-primary">{changedCount}</strong> / {totalCount} 项
          </span>
        )}
      </div>
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={executing ? onClose : requestClose}
          className={btnSecondaryCls}
        >
          {executing ? '后台运行并关闭' : '取消'}
        </button>
        <button
          type="button"
          onClick={onExecute}
          disabled={
            executing || loading || conflictCount > 0 || changedCount === 0 || Boolean(previewErr)
          }
          className={btnPrimaryCls}
        >
          {executing ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Wand2 className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          执行重命名 ({changedCount})
        </button>
      </div>
    </div>
  );
}
