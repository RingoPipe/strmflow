import { Loader2, Pause, Pencil, Play, Square, Trash2 } from 'lucide-react';
import { btnDangerCls, btnGhostCls, stickyActionTdCls } from '../../UiPrimitives';
import type { DriveRowActionHandlers, DriveRowViewModel } from './driveListTypes';

export function DriveRowActions({
  row,
  actions,
}: {
  row: DriveRowViewModel;
  actions: DriveRowActionHandlers;
}) {
  const { drive, hasWatch, activeJob, pendingJob, isBusy } = row;

  return (
    <td
      className={`${stickyActionTdCls} ${
        isBusy
          ? '!bg-blue-50 dark:!bg-blue-950/60 group-hover/row:!bg-blue-50 dark:group-hover/row:!bg-blue-950/70'
          : ''
      }`}
    >
      <div className="inline-flex items-center gap-1.5">
        <button type="button" onClick={() => actions.onBrowse(drive)} className={btnGhostCls}>
          浏览目录
        </button>
        <button
          type="button"
          disabled={isBusy}
          onClick={() => void actions.onIncrementalSync(drive)}
          className={btnGhostCls}
        >
          增量
        </button>
        {activeJob && (activeJob.can_pause || activeJob.can_cancel) ? (
          <>
            {activeJob.can_pause && activeJob.state !== 'cancelling' && (
              <button
                type="button"
                onClick={() =>
                  void actions.onControlJob(
                    activeJob,
                    activeJob.state === 'paused' ? 'resume' : 'pause'
                  )
                }
                className={btnGhostCls}
              >
                {activeJob.state === 'paused' ? (
                  <>
                    <Play className="h-3 w-3 text-blue-600" /> 继续
                  </>
                ) : (
                  <>
                    <Pause className="h-3 w-3 text-amber-600" /> 暂停
                  </>
                )}
              </button>
            )}
            {activeJob.can_cancel && (
              <button
                type="button"
                disabled={activeJob.state === 'cancelling'}
                onClick={() => void actions.onControlJob(activeJob, 'cancel')}
                className={btnDangerCls}
              >
                <Square className="h-3 w-3" />{' '}
                {activeJob.state === 'cancelling' ? '停止中' : '停止'}
              </button>
            )}
          </>
        ) : (
          <button
            type="button"
            disabled={isBusy}
            onClick={() => void actions.onFullTreePull(drive)}
            className={btnGhostCls}
          >
            {pendingJob?.label === '全量拉取目录树' ? (
              <>
                <Loader2 className="h-3 w-3 animate-spin" /> 拉取中
              </>
            ) : (
              '全量拉取'
            )}
          </button>
        )}
        <button
          type="button"
          onClick={() => void actions.onToggleWatch(drive, hasWatch)}
          className={btnGhostCls}
        >
          {hasWatch ? '停用Push' : '注册Push'}
        </button>
        <button
          type="button"
          onClick={() => actions.onLoadDuplicates(drive.drive_id)}
          className={btnGhostCls}
        >
          重名检测
        </button>
        <button
          type="button"
          title="编辑网盘（换绑账号 / 改名 / 改备注）"
          onClick={() => actions.onEditDrive(drive)}
          className={btnGhostCls}
        >
          <Pencil className="h-3.5 w-3.5" /> 编辑
        </button>
        <button
          type="button"
          disabled={isBusy}
          aria-label={`移除网盘 ${drive.drive_name}`}
          title="移除网盘"
          onClick={() => void actions.onDeleteDrive(drive)}
          className={btnDangerCls}
        >
          <Trash2 className="h-3.5 w-3.5" />
        </button>
      </div>
    </td>
  );
}
