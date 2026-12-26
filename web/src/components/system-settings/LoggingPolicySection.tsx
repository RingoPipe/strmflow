import { useEffect, useRef, useState } from 'react';
import { Trash2 } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import { logsApi } from '../../api/logs';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { btnDangerCls, inputCls, selectCls } from '../ui/styles';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { useConfirm } from '../ui/confirmContext';
import { isValidCronExpression, sanitizeErrorMessage } from './systemSettingsHelpers';

interface LoggingPolicySectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function LoggingPolicySection({ draft, onChange }: LoggingPolicySectionProps) {
  const confirmDialog = useConfirm();
  const [clearing, setClearing] = useState(false);
  const [statusMessage, setStatusMessage] = useState('');
  const clearingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const logDirError =
    draft.logging.log_save_enabled && !draft.logging.log_dir.trim()
      ? '开启写入磁盘日志时，日志存储目录不能为空'
      : undefined;
  const minLogMaxSizeMb = draft.logging.log_save_enabled ? 1 : 0;
  const maxSizeError =
    !Number.isFinite(draft.logging.log_max_size_mb) ||
    draft.logging.log_max_size_mb < minLogMaxSizeMb ||
    draft.logging.log_max_size_mb > 10240
      ? draft.logging.log_save_enabled
        ? '启用日志保存时，单文件上限需在 1–10240 MB 之间'
        : '单文件上限需在 0–10240 MB 之间'
      : undefined;
  const minRetentionDays = draft.logging.cleanup_enabled ? 1 : 0;
  const retentionError =
    !Number.isFinite(draft.logging.retention_days) ||
    draft.logging.retention_days < minRetentionDays ||
    draft.logging.retention_days > 3650
      ? draft.logging.cleanup_enabled
        ? '启用日志清理时，保留天数需在 1–3650 天之间'
        : '保留天数需在 0–3650 天之间'
      : undefined;
  const cronError =
    draft.logging.cleanup_enabled && !isValidCronExpression(draft.logging.cleanup_cron)
      ? '清理 Cron 表达式格式无效（需为 5 位或 6 位标准字段）'
      : undefined;

  const handleClearLogs = async () => {
    if (clearingRef.current) return;
    if (
      !(await confirmDialog({
        title: '清理历史日志',
        message: '确认删除日志目录下的全部历史日志文件？',
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    if (!mountedRef.current || clearingRef.current) return;
    clearingRef.current = true;
    setClearing(true);
    try {
      const res = await logsApi.clearFileLogs();
      if (!mountedRef.current) return;
      const msg = `已删除 ${res.removed_files} 个日志文件`;
      setStatusMessage(msg);
      notify('info', msg);
    } catch (err: unknown) {
      if (!mountedRef.current) return;
      const msg = sanitizeErrorMessage(getErrorMessage(err));
      setStatusMessage(msg);
      notify('error', msg);
    } finally {
      clearingRef.current = false;
      if (mountedRef.current) {
        setClearing(false);
      }
    }
  };

  return (
    <div className="max-w-2xl space-y-1">
      <FormRow label="日志级别">
        <FieldSelect
          value={draft.logging.log_level}
          onChange={(e) =>
            onChange({
              ...draft,
              logging: { ...draft.logging, log_level: e.target.value },
            })
          }
          className={`${selectCls} w-48`}
        >
          <option value="quiet">quiet (仅告警与错误)</option>
          <option value="info">info (标准)</option>
          <option value="debug">debug (调试)</option>
          <option value="trace">trace (全量追踪)</option>
          <option value="warn">warn (仅告警及以上)</option>
          <option value="error">error (仅错误)</option>
          <option value="off">off (关闭日志输出)</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="写入磁盘日志">
        <div className="pt-1">
          <Switch
            checked={draft.logging.log_save_enabled}
            onChange={(v) =>
              onChange({
                ...draft,
                logging: { ...draft.logging, log_save_enabled: v },
              })
            }
          />
        </div>
      </FormRow>
      <FormRow label="日志存储目录" error={logDirError}>
        <FieldInput
          spellCheck={false}
          value={draft.logging.log_dir}
          onChange={(e) =>
            onChange({
              ...draft,
              logging: { ...draft.logging, log_dir: e.target.value },
            })
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="单文件上限 (MB)" error={maxSizeError}>
        <FieldInput
          type="number"
          min={minLogMaxSizeMb}
          max={10240}
          value={draft.logging.log_max_size_mb}
          onChange={(e) =>
            onChange({
              ...draft,
              logging: {
                ...draft.logging,
                log_max_size_mb: Math.max(minLogMaxSizeMb, Number(e.target.value) || 10),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="过期日志清理">
        <div className="pt-1">
          <Switch
            checked={draft.logging.cleanup_enabled}
            onChange={(v) =>
              onChange({
                ...draft,
                logging: { ...draft.logging, cleanup_enabled: v },
              })
            }
          />
        </div>
      </FormRow>
      <FormRow label="保留天数" error={retentionError}>
        <FieldInput
          type="number"
          min={minRetentionDays}
          max={3650}
          value={draft.logging.retention_days}
          onChange={(e) =>
            onChange({
              ...draft,
              logging: {
                ...draft.logging,
                retention_days: Math.max(minRetentionDays, Number(e.target.value) || 7),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="清理 Cron" error={cronError}>
        <FieldInput
          spellCheck={false}
          value={draft.logging.cleanup_cron}
          onChange={(e) =>
            onChange({
              ...draft,
              logging: { ...draft.logging, cleanup_cron: e.target.value },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="磁盘清理" group>
        <button
          type="button"
          disabled={clearing}
          aria-busy={clearing || undefined}
          onClick={() => void handleClearLogs()}
          className={btnDangerCls}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />{' '}
          {clearing ? '清理中...' : '立即清理日志文件'}
        </button>
      </FormRow>
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only !mt-0">
        {statusMessage}
      </div>
    </div>
  );
}
