import React from 'react';
import { Loader2, RefreshCw } from 'lucide-react';
import type { SyncTask } from '../../../../types/tasks';
import { FieldInput, FieldSelect, FormField } from '../../../ui/FormControls';
import { btnPrimaryCls, inputCls, selectCls } from '../../../ui/styles';

export function CompareStrmForm({
  formRef,
  driveTasks,
  taskId,
  localDir,
  localDirError,
  loading,
  onTaskChange,
  onLocalDirChange,
  onSubmit,
}: {
  formRef: React.RefObject<HTMLFormElement>;
  driveTasks: SyncTask[];
  taskId: string;
  localDir: string;
  localDirError?: string;
  loading: boolean;
  onTaskChange: (taskId: string) => void;
  onLocalDirChange: (localDir: string) => void;
  onSubmit: (e: React.FormEvent) => void;
}) {
  return (
    <form
      ref={formRef}
      noValidate
      onSubmit={onSubmit}
      className="grid grid-cols-1 sm:grid-cols-[1fr_1fr_auto] gap-2.5 items-start"
    >
      <FormField label="关联同步任务">
        <FieldSelect
          value={taskId}
          onChange={(e) => onTaskChange(e.target.value)}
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
      <FormField label="本地 STRM 目录" required={!taskId} error={localDirError}>
        <FieldInput
          value={localDir}
          onChange={(e) => onLocalDirChange(e.target.value)}
          placeholder="/Media/strm/..."
          className={inputCls}
        />
      </FormField>
      <button type="submit" disabled={loading} className={`${btnPrimaryCls} sm:mt-5`}>
        {loading ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        ) : (
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
        )}
        开始对照
      </button>
    </form>
  );
}
