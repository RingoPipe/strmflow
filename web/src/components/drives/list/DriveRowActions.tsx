import {
  CopyCheck,
  FolderTree,
  Loader2,
  Pause,
  Pencil,
  Play,
  Radio,
  RefreshCw,
  Square,
  Trash2,
} from 'lucide-react';
import { isOpenListDrive } from '../../../types/drives';
import { RowActionMenu, type RowActionItem } from '../../ui/PrecisionPrimitives';
import { btnDangerCls, btnGhostCls, stickyActionTdCls } from '../../ui/styles';
import type { DriveRowActionHandlers, DriveRowViewModel } from './driveListTypes';

export function DriveRowActionButtons({
  row,
  actions,
}: {
  row: DriveRowViewModel;
  actions: DriveRowActionHandlers;
}) {
  const { drive, hasWatch, activeJob, pendingJob, isBusy } = row;
  const openList = isOpenListDrive(drive);

  const menuItems: RowActionItem[] = [
    {
      key: 'browse',
      label: '浏览目录树',
      icon: <FolderTree className="h-3.5 w-3.5" aria-hidden="true" />,
      onSelect: () => actions.onBrowse(drive),
    },
    ...(!openList
      ? [
          {
            key: 'incremental',
            label: '增量同步',
            icon: <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />,
            disabled: isBusy,
            onSelect: () => {
              void actions.onIncrementalSync(drive);
            },
          },
          {
            key: 'watch',
            label: hasWatch ? '停用 Push 监听' : '注册 Push 监听',
            icon: <Radio className="h-3.5 w-3.5" aria-hidden="true" />,
            onSelect: () => {
              void actions.onToggleWatch(drive, hasWatch);
            },
          },
          {
            key: 'duplicates',
            label: '重名检测与整合',
            icon: <CopyCheck className="h-3.5 w-3.5" aria-hidden="true" />,
            onSelect: () => actions.onLoadDuplicates(drive.drive_id),
          },
        ]
      : []),
    {
      key: 'edit',
      label: '编辑网盘',
      icon: <Pencil className="h-3.5 w-3.5" aria-hidden="true" />,
      separatorBefore: true,
      onSelect: () => actions.onEditDrive(drive),
    },
    {
      key: 'delete',
      label: '移除网盘',
      icon: <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />,
      danger: true,
      disabled: isBusy,
      onSelect: () => {
        void actions.onDeleteDrive(drive);
      },
    },
  ];

  return (
    <div className="inline-flex shrink-0 items-center justify-center gap-1.5">
      {activeJob && (activeJob.can_pause || activeJob.can_cancel) ? (
        <>
          {activeJob.can_pause && activeJob.state !== 'cancelling' && (
            <button
              type="button"
              aria-label={
                activeJob.state === 'paused'
                  ? `继续 ${drive.drive_name}`
                  : `暂停 ${drive.drive_name}`
              }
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
                  <Play className="h-3 w-3 text-ink-success" aria-hidden="true" /> 继续
                </>
              ) : (
                <>
                  <Pause className="h-3 w-3 text-ink-warning" aria-hidden="true" /> 暂停
                </>
              )}
            </button>
          )}
          {activeJob.can_cancel && (
            <button
              type="button"
              disabled={activeJob.state === 'cancelling'}
              aria-label={`${activeJob.state === 'cancelling' ? '停止中' : '停止'} ${drive.drive_name}`}
              onClick={() => void actions.onControlJob(activeJob, 'cancel')}
              className={btnDangerCls}
            >
              <Square className="h-3 w-3" aria-hidden="true" />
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
              <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" /> 拉取中
            </>
          ) : (
            '全量'
          )}
        </button>
      )}
      <RowActionMenu ariaLabel={`更多网盘操作：${drive.drive_name}`} items={menuItems} />
    </div>
  );
}

export function DriveRowActions({
  row,
  actions,
}: {
  row: DriveRowViewModel;
  actions: DriveRowActionHandlers;
}) {
  return (
    <td className={`${stickyActionTdCls} border-b-0`}>
      <DriveRowActionButtons row={row} actions={actions} />
    </td>
  );
}
