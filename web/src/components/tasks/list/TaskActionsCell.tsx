import { useEffect, useRef, useState } from 'react';
import {
  Copy,
  Edit3,
  FlaskConical,
  FolderSearch,
  RefreshCw,
  SearchCheck,
  Trash2,
} from 'lucide-react';
import type { SyncTask } from '../../../types/tasks';
import { tasksApi } from '../../../api/tasks';
import { refreshTasksDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { runMutation } from '../../../utils/runMutation';
import { hasLocalMountTarget } from '../../../utils/taskHelpers';
import { RowActionMenu, type RowActionItem } from '../../ui/PrecisionPrimitives';
import { btnGhostCls, stickyActionTdCls } from '../../ui/styles';
import { useConfirm } from '../../ui/confirmContext';
import { useTasksListContext } from './tasksListContext';

export function TaskActionButtons({ task, isTaskBusy }: { task: SyncTask; isTaskBusy: boolean }) {
  const { onRunTask, onEditTask, onCloneTask, onOpenLibraryAudit } = useTasksListContext();
  const confirmDialog = useConfirm();
  const [deleting, setDeleting] = useState(false);
  const deletingRef = useRef(false);
  const mountedRef = useRef(true);
  const hasLocalMount = hasLocalMountTarget(task);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleDelete = async () => {
    if (deletingRef.current) return;
    deletingRef.current = true;
    if (mountedRef.current) setDeleting(true);
    try {
      if (
        !(await confirmDialog({
          title: '删除同步任务',
          message: `确认删除任务「${task.name}」？`,
          confirmLabel: '确认删除',
        }))
      ) {
        return;
      }
      if (!mountedRef.current) return;
      await runMutation(async () => {
        await tasksApi.deleteTask(task.id);
        await refreshTasksDomain();
      }, notify);
    } finally {
      deletingRef.current = false;
      if (mountedRef.current) setDeleting(false);
    }
  };

  const menuItems: RowActionItem[] = [
    ...(task.drive_id
      ? [
          {
            key: 'incremental',
            label: '增量同步（拉取最新变更）',
            icon: <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />,
            disabled: isTaskBusy,
            onSelect: () => onRunTask(task, 'incremental_api', false),
          },
          {
            key: 'dry-tree',
            label: '演练：树同步（不落盘）',
            icon: <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />,
            disabled: isTaskBusy,
            onSelect: () => onRunTask(task, 'full_tree', true),
          },
          {
            key: 'dry-inc',
            label: '演练：增量同步（不落盘）',
            icon: <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />,
            disabled: isTaskBusy,
            onSelect: () => onRunTask(task, 'incremental_api', true),
          },
        ]
      : []),
    ...(hasLocalMount
      ? [
          ...(task.drive_id
            ? [
                {
                  key: 'full-local',
                  label: '扫描本地挂载目录',
                  icon: <FolderSearch className="h-3.5 w-3.5" aria-hidden="true" />,
                  disabled: isTaskBusy,
                  onSelect: () => onRunTask(task, 'full_local', false),
                },
              ]
            : []),
          {
            key: 'dry-local',
            label: '演练：扫描本地目录',
            icon: <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />,
            disabled: isTaskBusy,
            onSelect: () => onRunTask(task, 'full_local', true),
          },
        ]
      : []),
    ...(onOpenLibraryAudit
      ? [
          {
            key: 'library-audit',
            label: '媒体库体检',
            icon: <SearchCheck className="h-3.5 w-3.5" aria-hidden="true" />,
            separatorBefore: true,
            onSelect: () => onOpenLibraryAudit(task),
          },
        ]
      : []),
    {
      key: 'edit',
      label: '编辑任务配置',
      icon: <Edit3 className="h-3.5 w-3.5" aria-hidden="true" />,
      separatorBefore: !onOpenLibraryAudit,
      onSelect: () => onEditTask(task),
    },
    {
      key: 'clone',
      label: '克隆任务',
      icon: <Copy className="h-3.5 w-3.5" aria-hidden="true" />,
      onSelect: () => onCloneTask(task),
    },
    {
      key: 'delete',
      label: '删除任务',
      icon: <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />,
      danger: true,
      disabled: deleting,
      separatorBefore: true,
      onSelect: () => {
        void handleDelete();
      },
    },
  ];

  return (
    <div className="inline-flex items-center justify-center gap-1.5">
      {task.drive_id ? (
        <button
          type="button"
          title="按本地目录树全量对齐生成 STRM"
          disabled={isTaskBusy}
          aria-busy={isTaskBusy || undefined}
          onClick={() => onRunTask(task, 'full_tree', false)}
          className={btnGhostCls}
        >
          树同步
        </button>
      ) : hasLocalMount ? (
        <button
          type="button"
          title="直接遍历本地 Rclone 挂载目录执行对账"
          disabled={isTaskBusy}
          aria-busy={isTaskBusy || undefined}
          onClick={() => onRunTask(task, 'full_local', false)}
          className={btnGhostCls}
        >
          扫本地
        </button>
      ) : null}
      <RowActionMenu ariaLabel={`更多任务操作：${task.name}`} items={menuItems} />
    </div>
  );
}

export function TaskActionsCell(props: { task: SyncTask; isTaskBusy: boolean }) {
  return (
    <td className={`${stickyActionTdCls} border-b-0`}>
      <TaskActionButtons {...props} />
    </td>
  );
}
