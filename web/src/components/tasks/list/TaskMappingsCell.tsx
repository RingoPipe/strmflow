import type { SyncTask, TaskFolderMapping } from '../../../types';
import { FormattedPath, MetaTag, tableTdCls } from '../../UiPrimitives';

export function TaskMappingsCell({
  task,
  mappings,
}: {
  task: SyncTask;
  mappings: TaskFolderMapping[];
}) {
  return (
    <td className={`${tableTdCls} border-b-0 max-w-md`}>
      <div className="flex flex-wrap items-center gap-1.5">
        {mappings.slice(0, 2).map((m, idx) => (
          <span key={idx} className="text-[11.5px] max-w-xs truncate">
            <FormattedPath path={m.cloud_path || '/'} />
            {m.strm_sub_dir ? (
              <span className="font-mono text-ink-muted"> → {m.strm_sub_dir}</span>
            ) : null}
          </span>
        ))}
        {mappings.length > 2 && <MetaTag>+{mappings.length - 2}</MetaTag>}
      </div>
      <div
        title={task.strm_output_dir}
        className="mt-1 font-mono text-[11px] text-ink-muted truncate max-w-sm"
      >
        → {task.strm_output_dir}
      </div>
    </td>
  );
}
