import React, { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { FilePlus2, Loader2, RefreshCw, Trash2 } from 'lucide-react';
import type { FmCompareStrmResp } from '../../../types/filemanager';
import type { SyncTask } from '../../../types/tasks';
import { fileManagerApi } from '../../../api/filemanager';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { notify } from '../../../stores/toastStore';
import { FieldInput, FieldSelect, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { PathDisplay } from '../../ui/PathDisplay';
import { TabPanel, UnderlineTabs } from '../../ui/UnderlineTabs';
import { btnDangerCls, btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { useConfirm } from '../../ui/confirmContext';
import { formatBytes } from '../../../utils/format';
import { getErrorMessage } from '../../../utils/error';

export function CompareStrmModal({
  open = true,
  driveId,
  folderId,
  cloudPath,
  tasks,
  onClose,
}: {
  open?: boolean;
  driveId: string;
  folderId: string;
  cloudPath: string;
  tasks: SyncTask[];
  onClose: () => void;
}) {
  const confirmDialog = useConfirm();
  const formRef = useRef<HTMLFormElement | null>(null);
  const { errors: fieldErrors, validate, clearError } = useFieldErrors<'localDir'>(formRef);
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const [taskId, setTaskId] = useState(driveTasks[0]?.id || '');
  const [localDir, setLocalDir] = useState(driveTasks[0]?.strm_output_dir || '');
  const [result, setResult] = useState<FmCompareStrmResp | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [fixing, setFixing] = useState(false);
  const [tab, setTab] = useState<'missing' | 'orphan'>('missing');
  const tabsPrefix = useId();

  const runCompare = useCallback(
    async (e?: React.FormEvent) => {
      e?.preventDefault();
      setSubmitError(null);
      if (
        !validate({
          localDir:
            !taskId && !localDir.trim() ? '请选择关联同步任务或填写本地 STRM 目录' : undefined,
        })
      ) {
        return;
      }
      setLoading(true);
      try {
        const res = await fileManagerApi.fmCompareStrm({
          drive_id: driveId,
          folder_id: folderId,
          task_id: taskId,
          local_strm_dir: localDir.trim(),
        });
        setResult(res);
      } catch (err: unknown) {
        setSubmitError(getErrorMessage(err, '对照失败'));
      } finally {
        setLoading(false);
      }
    },
    [driveId, folderId, localDir, taskId, validate]
  );

  const initialCompareRef = useRef({
    shouldRun: Boolean(taskId || localDir.trim()),
    run: runCompare,
  });
  initialCompareRef.current.run = runCompare;

  useEffect(() => {
    if (initialCompareRef.current.shouldRun) {
      void initialCompareRef.current.run();
    }
  }, []);

  const handleGenerateMissing = async () => {
    if (!result || result.missing_local.length === 0) return;
    setFixing(true);
    try {
      const res = await fileManagerApi.fmSync({
        drive_id: driveId,
        item_ids: result.missing_local.map((m) => m.node_id),
        task_id: taskId,
        output_dir: localDir.trim() || result.local_strm_dir,
        force_overwrite_strm: false,
        download_missing_meta: false,
        notify_emby: true,
      });
      notify('success', `已补生成 ${res.succeeded} 个缺失 STRM`);
      await runCompare();
    } catch (e: unknown) {
      setSubmitError(getErrorMessage(e, '补生成失败'));
    } finally {
      setFixing(false);
    }
  };

  const handleDeleteOrphans = async () => {
    if (!result || result.orphan_local.length === 0) return;
    if (
      !(await confirmDialog({
        title: '清理孤儿 STRM 文件',
        message: `确定删除本地多余的 ${result.orphan_local.length} 个孤儿 STRM 文件吗？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    setFixing(true);
    try {
      const res = await fileManagerApi.fmDelete({
        medium: 'local',
        item_ids: result.orphan_local.map((o) => o.local_path),
      });
      notify('success', `已清理 ${res.succeeded} 个孤儿 STRM`);
      await runCompare();
    } catch (e: unknown) {
      setSubmitError(getErrorMessage(e, '清理失败'));
    } finally {
      setFixing(false);
    }
  };

  return (
    <Modal
      open={open}
      title={`网盘 ↔ 本地 STRM 对照 · ${cloudPath}`}
      widthCls="max-w-4xl"
      heightCls="sm:sf-modal-h-660"
      error={submitError}
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          {fixing ? '后台运行并关闭' : '关闭'}
        </button>
      }
    >
      <div className="space-y-4">
        <form
          ref={formRef}
          noValidate
          onSubmit={(e) => void runCompare(e)}
          className="grid grid-cols-1 sm:grid-cols-[1fr_1fr_auto] gap-2.5 items-start"
        >
          <FormField label="关联同步任务">
            <FieldSelect
              value={taskId}
              onChange={(e) => {
                const nextId = e.target.value;
                setTaskId(nextId);
                clearError('localDir');
                setSubmitError(null);
                const found = driveTasks.find((t) => t.id === nextId);
                if (found) setLocalDir(found.strm_output_dir);
              }}
              className={selectCls}
            >
              <option value="">-- 手动指定本地目录 --</option>
              {driveTasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </FieldSelect>
          </FormField>
          <FormField label="本地 STRM 目录" required={!taskId} error={fieldErrors.localDir}>
            <FieldInput
              value={localDir}
              onChange={(e) => {
                clearError('localDir');
                setSubmitError(null);
                setLocalDir(e.target.value);
              }}
              placeholder="/Media/strm/..."
              className={inputCls}
            />
          </FormField>
          <button type="submit" disabled={loading} className={`${btnPrimaryCls} sm:mt-5`}>
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5" />
            )}
            开始对照
          </button>
        </form>

        {result && (
          <>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3">
              <div className="rounded-lg border border-border-success bg-surface-success px-4 py-3">
                <div className="text-xs text-ink-muted">已匹配正常</div>
                <div className="text-xl font-bold text-ink-success mt-0.5">
                  {result.matched_count}
                </div>
              </div>
              <div className="rounded-lg border border-border-warning bg-surface-warning px-4 py-3">
                <div className="text-xs text-ink-muted">云端有 · 本地缺失</div>
                <div className="text-xl font-bold text-ink-warning mt-0.5">
                  {result.missing_local.length}
                </div>
              </div>
              <div className="rounded-lg border border-border-danger bg-surface-danger px-4 py-3">
                <div className="text-xs text-ink-muted">本地多余 · 孤儿 STRM</div>
                <div className="text-xl font-bold text-ink-danger mt-0.5">
                  {result.orphan_local.length}
                </div>
              </div>
            </div>

            <UnderlineTabs
              ariaLabel="STRM 差异对比结果视图"
              idPrefix={tabsPrefix}
              active={tab}
              onChange={setTab}
              tabs={[
                { key: 'missing', label: '本地缺失', count: result.missing_local.length },
                { key: 'orphan', label: '本地孤儿', count: result.orphan_local.length },
              ]}
              right={
                tab === 'missing' && result.missing_local.length > 0 ? (
                  <button
                    type="button"
                    disabled={fixing}
                    onClick={() => void handleGenerateMissing()}
                    className={btnPrimaryCls}
                  >
                    {fixing ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <FilePlus2 className="h-3.5 w-3.5" />
                    )}
                    补生成缺失 STRM
                  </button>
                ) : tab === 'orphan' && result.orphan_local.length > 0 ? (
                  <button
                    type="button"
                    disabled={fixing}
                    onClick={() => void handleDeleteOrphans()}
                    className={btnDangerCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    清理全部孤儿
                  </button>
                ) : null
              }
            />

            <TabPanel
              id={`${tabsPrefix}-panel-${tab}`}
              labelledBy={`${tabsPrefix}-tab-${tab}`}
              className="rounded-lg border border-border-default max-h-64 overflow-y-auto divide-y divide-border-subtle"
            >
              {tab === 'missing' ? (
                result.missing_local.length === 0 ? (
                  <div className="py-10 text-center text-xs text-ink-muted">
                    本地 STRM 完整，没有缺失项
                  </div>
                ) : (
                  result.missing_local.map((m) => (
                    <div
                      key={m.node_id}
                      className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
                    >
                      <div className="min-w-0 flex-1">
                        <PathDisplay value={m.rel_path} className="text-ink-primary" />
                      </div>
                      <span className="font-mono text-ink-muted shrink-0">
                        {formatBytes(m.size)}
                      </span>
                    </div>
                  ))
                )
              ) : result.orphan_local.length === 0 ? (
                <div className="py-10 text-center text-xs text-ink-muted">
                  没有发现孤儿 STRM 文件
                </div>
              ) : (
                result.orphan_local.map((o) => (
                  <div
                    key={o.local_path}
                    className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
                  >
                    <div className="min-w-0 flex-1">
                      <PathDisplay value={o.rel_path} className="text-ink-primary" />
                    </div>
                    <span className="text-[11px] text-ink-danger shrink-0">仅本地存在</span>
                  </div>
                ))
              )}
            </TabPanel>
          </>
        )}
      </div>
    </Modal>
  );
}
