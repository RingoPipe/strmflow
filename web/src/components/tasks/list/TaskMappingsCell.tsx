import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';
import { FormattedPath, MetaTag } from '../../ui/PrecisionPrimitives';
import { PathDisplay } from '../../ui/PathDisplay';
import { tableTdCls } from '../../ui/styles';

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
          <span key={idx} className="inline-flex items-center gap-1 text-[11.5px] max-w-xs min-w-0">
            <FormattedPath path={m.cloud_path || '/'} className="min-w-0" />
            {m.strm_sub_dir ? (
              <PathDisplay
                value={m.strm_sub_dir}
                prefix="→ "
                className="text-[11.5px] text-ink-muted max-w-[10rem]"
              />
            ) : null}
          </span>
        ))}
        {mappings.length > 2 && <MetaTag>+{mappings.length - 2}</MetaTag>}
      </div>
      <div className="mt-1 max-w-sm min-w-0">
        <PathDisplay
          value={task.strm_output_dir}
          prefix="→ "
          className="text-[11px] text-ink-muted"
        />
      </div>
    </td>
  );
}
