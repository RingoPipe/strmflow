import type { SyncTask, TaskFolderMapping } from '../../../types';
import { tableTdCls } from '../../UiPrimitives';

export function TaskMappingsCell({
  task,
  mappings,
}: {
  task: SyncTask;
  mappings: TaskFolderMapping[];
}) {
  return (
    <td className={`${tableTdCls} max-w-md`}>
      <div className="flex flex-wrap gap-1">
        {mappings.slice(0, 2).map((m, idx) => (
          <span
            key={idx}
            className="inline-flex items-center rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-xs text-slate-700 dark:text-zinc-300 max-w-xs truncate"
          >
            {m.cloud_path || '/'}
            {m.strm_sub_dir ? ` → ${m.strm_sub_dir}` : ''}
          </span>
        ))}
        {mappings.length > 2 && (
          <span className="rounded bg-blue-50 dark:bg-blue-950/60 px-1.5 py-0.5 text-xs text-blue-600 dark:text-blue-400">
            +{mappings.length - 2}
          </span>
        )}
      </div>
      <div
        title={task.strm_output_dir}
        className="mt-1 font-mono text-[11px] text-ink-muted truncate max-w-sm"
      >
        输出: {task.strm_output_dir}
      </div>
    </td>
  );
}
