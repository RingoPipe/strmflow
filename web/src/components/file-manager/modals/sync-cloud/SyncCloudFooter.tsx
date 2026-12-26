import { FolderSync, Loader2, Play } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../../ui/styles';

export function SyncCloudFooter({
  running,
  canRun,
  onClose,
  requestClose,
  onRunSync,
}: {
  running: boolean;
  canRun: boolean;
  onClose: () => void;
  requestClose: () => void;
  onRunSync: (dryRun: boolean) => void;
}) {
  return (
    <div className="flex w-full flex-wrap items-center justify-between gap-2">
      <span className="text-[11px] text-ink-muted">
        可先点「预演」核对将生成的 STRM 与元数据变动，再执行落盘。
      </span>
      <div className="flex items-center gap-2 shrink-0">
        <button
          type="button"
          onClick={running ? onClose : requestClose}
          className={btnSecondaryCls}
        >
          {running ? '后台运行并关闭' : '关闭'}
        </button>
        <button
          type="button"
          disabled={running || !canRun}
          onClick={() => onRunSync(true)}
          className={btnSecondaryCls}
        >
          {running ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Play className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          先预演 (Dry-Run)
        </button>
        <button
          type="button"
          disabled={running || !canRun}
          onClick={() => onRunSync(false)}
          className={btnPrimaryCls}
        >
          {running ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <FolderSync className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          开始同步
        </button>
      </div>
    </div>
  );
}
