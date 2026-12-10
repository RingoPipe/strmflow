import type { SyncTask } from '../../../types';
import { tableTdCls } from '../../UiPrimitives';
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
    <td className={`${tableTdCls} whitespace-nowrap`}>
      <div className="font-semibold text-slate-900 dark:text-zinc-100">{task.name}</div>
      <div className="mt-0.5 text-xs text-ink-muted">{sourceLabel}</div>
      {task.drive_id && (
        <div className="mt-1 flex flex-wrap items-center gap-1">
          {boundPool ? (
            <span
              title={`已自动继承网盘绑定的号池「${boundPool.name}」（${poolSize} 账号）`}
              className="inline-flex items-center rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
            >
              {boundPool.name} ({poolSize})
            </span>
          ) : (
            <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
              单主账号
            </span>
          )}
          {task.download_missing_meta ? (
            <span
              title={metaDownloadTooltip}
              className={`inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                isAutoConc
                  ? 'bg-emerald-50 dark:bg-emerald-950/50 border-emerald-200/80 dark:border-emerald-800/70 text-emerald-700 dark:text-emerald-300'
                  : 'bg-slate-50 dark:bg-zinc-900 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
              }`}
            >
              下载 {isAutoConc ? `自动 ${effMetaConc}流` : `手动 ${effMetaConc}流`}
            </span>
          ) : (
            <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
              仅 STRM
            </span>
          )}
        </div>
      )}
    </td>
  );
}
