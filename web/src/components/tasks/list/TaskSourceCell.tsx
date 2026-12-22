import type { SyncTask } from '../../../types/tasks';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { tableTdCls } from '../../ui/styles';
import type { TaskRowDerivedState } from './tasksListTypes';

export function TaskSourceCell({
  task,
  derived,
}: {
  task: SyncTask;
  derived: TaskRowDerivedState;
}) {
  const { boundPool, poolSize, isAutoConc, effMetaConc, metaDownloadTooltip, sourceLabel } =
    derived;

  return (
    <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
      <div className="flex items-center gap-2 flex-wrap">
        <span className={`font-semibold ${task.enabled ? 'text-ink-primary' : 'text-ink-muted'}`}>
          {task.name}
        </span>
        {sourceLabel && <MetaTag>{sourceLabel}</MetaTag>}
      </div>
      {task.drive_id && (
        <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-ink-muted">
          <span
            title={
              boundPool
                ? `已自动继承网盘绑定的号池「${boundPool.name}」（${poolSize} 账号）`
                : '使用单主账号调度'
            }
          >
            {boundPool ? `${boundPool.name} (${poolSize})` : '单主账号'}
          </span>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          {task.download_missing_meta ? (
            <span title={metaDownloadTooltip} className="font-mono tabular-nums">
              {isAutoConc ? `自动 ${effMetaConc} 流` : `手动 ${effMetaConc} 流`}
            </span>
          ) : (
            <span>仅 STRM</span>
          )}
        </div>
      )}
    </td>
  );
}
