import { btnDangerToolbarCls, btnSecondaryCls } from '../../ui/styles';

interface DeleteApprovalsFooterProps {
  hasOversized: boolean;
  canRejectAll: boolean;
  isBusy: boolean;
  hasAnyRunningApproval: boolean;
  onRejectAll: () => Promise<void>;
  onClose: () => void;
}

export function DeleteApprovalsFooter({
  hasOversized,
  canRejectAll,
  isBusy,
  hasAnyRunningApproval,
  onRejectAll,
  onClose,
}: DeleteApprovalsFooterProps) {
  return (
    <div className="flex flex-wrap w-full items-center justify-between gap-2">
      <span className="text-[11px] text-ink-muted">
        {hasOversized
          ? '超大元数据支持逐项勾选流式拉取、全部忽略（不再重复提醒）或直接关闭该任务提醒。'
          : '仅在净删除量触发保护阈值时挂起；确认无误可放行，误报可直接忽略。'}
      </span>
      <div className="flex items-center gap-2">
        {canRejectAll && (
          <button
            type="button"
            disabled={isBusy || hasAnyRunningApproval}
            onClick={() => void onRejectAll()}
            className={btnDangerToolbarCls}
          >
            全部忽略
          </button>
        )}
        <button type="button" disabled={isBusy} onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      </div>
    </div>
  );
}
