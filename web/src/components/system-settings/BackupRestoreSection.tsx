import React, { useEffect, useRef, useState } from 'react';
import { Download, Upload } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import { FormRow } from '../ui/FormControls';
import { btnSecondaryCls } from '../ui/styles';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import {
  buildConfigBackupFilename,
  sanitizeConfigForBackupExport,
  sanitizeErrorMessage,
} from './systemSettingsHelpers';

const MAX_BACKUP_FILE_BYTES = 10 * 1024 * 1024;

function isValidBackupConfigPayload(value: unknown): value is AppConfig {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    return false;
  }
  const record = value as Record<string, unknown>;
  const hasAuth =
    Boolean(record.auth) && typeof record.auth === 'object' && !Array.isArray(record.auth);
  const hasServer =
    Boolean(record.server) && typeof record.server === 'object' && !Array.isArray(record.server);
  return hasAuth && hasServer;
}

interface BackupRestoreSectionProps {
  draft: AppConfig;
  onRestoreConfig: (parsed: AppConfig) => Promise<void>;
}

export function BackupRestoreSection({ draft, onRestoreConfig }: BackupRestoreSectionProps) {
  const fileRef = useRef<HTMLInputElement | null>(null);
  const readerRef = useRef<FileReader | null>(null);
  const mountedRef = useRef(true);
  const restoringRef = useRef(false);
  const [restoring, setRestoring] = useState(false);
  const [statusMessage, setStatusMessage] = useState('');

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (readerRef.current) {
        readerRef.current.abort();
        readerRef.current = null;
      }
    };
  }, []);

  const handleExport = () => {
    const sanitized = sanitizeConfigForBackupExport(draft);
    const blob = new Blob([JSON.stringify(sanitized, null, 2)], {
      type: 'application/json',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = buildConfigBackupFilename();
    a.click();
    URL.revokeObjectURL(url);
    setStatusMessage('配置文件已导出');
  };

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    if (!f || restoringRef.current) return;
    if (f.size > MAX_BACKUP_FILE_BYTES) {
      const msg = '配置文件过大（最大支持 10 MB）';
      setStatusMessage(msg);
      notify('error', msg);
      e.target.value = '';
      return;
    }
    restoringRef.current = true;
    setRestoring(true);
    const r = new FileReader();
    readerRef.current = r;
    r.onabort = () => {
      if (readerRef.current === r) {
        readerRef.current = null;
      }
      restoringRef.current = false;
      if (mountedRef.current) {
        setRestoring(false);
      }
    };
    r.onerror = () => {
      if (readerRef.current === r) {
        readerRef.current = null;
      }
      restoringRef.current = false;
      if (!mountedRef.current) return;
      setRestoring(false);
      setStatusMessage('读取配置文件失败');
      notify('error', '读取配置文件失败');
    };
    r.onload = async () => {
      if (readerRef.current === r) {
        readerRef.current = null;
      }
      try {
        const parsed: unknown = JSON.parse(String(r.result));
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          throw new Error('配置文件必须是有效的 JSON 对象');
        }
        if (!isValidBackupConfigPayload(parsed)) {
          throw new Error('配置文件缺少必要的 auth 或 server 字段');
        }
        await onRestoreConfig(parsed);
        if (!mountedRef.current) return;
        setStatusMessage('配置已恢复');
        notify('success', '配置已恢复');
      } catch (err: unknown) {
        if (!mountedRef.current) return;
        const message = sanitizeErrorMessage(getErrorMessage(err));
        setStatusMessage(message);
        notify('error', message);
      } finally {
        restoringRef.current = false;
        if (mountedRef.current) {
          setRestoring(false);
        }
      }
    };
    r.readAsText(f);
    e.target.value = '';
  };

  return (
    <div className="max-w-xl space-y-3">
      <input
        ref={fileRef}
        type="file"
        aria-label="选择 JSON 配置文件"
        accept=".json"
        className="hidden"
        onChange={handleFileChange}
      />
      <FormRow
        label="导出配置"
        tip="导出当前系统配置为 JSON"
        extra="导出自动移除密码、API Key、Bot Token、Webhook 密钥及敏感请求头。"
        group
      >
        <button type="button" onClick={handleExport} className={btnSecondaryCls}>
          <Download className="h-3.5 w-3.5" aria-hidden="true" /> 导出 JSON 配置文件
        </button>
      </FormRow>
      <FormRow
        label="导入恢复"
        extra="当前实例恢复时留空密钥自动保留；新实例导入后需补填凭证。"
        group
      >
        <button
          type="button"
          disabled={restoring}
          aria-busy={restoring || undefined}
          onClick={() => fileRef.current?.click()}
          className={btnSecondaryCls}
        >
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />{' '}
          {restoring ? '恢复中...' : '选择 JSON 文件恢复'}
        </button>
      </FormRow>
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only !mt-0">
        {statusMessage}
      </div>
    </div>
  );
}
