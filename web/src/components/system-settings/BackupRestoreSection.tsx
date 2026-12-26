import React, { useRef } from 'react';
import { Download, Upload } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import { FormRow } from '../ui/FormControls';
import { btnSecondaryCls } from '../ui/styles';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { buildConfigBackupFilename } from './systemSettingsHelpers';

interface BackupRestoreSectionProps {
  draft: AppConfig;
  onRestoreConfig: (parsed: AppConfig) => Promise<void>;
}

export function BackupRestoreSection({ draft, onRestoreConfig }: BackupRestoreSectionProps) {
  const fileRef = useRef<HTMLInputElement | null>(null);

  const handleExport = () => {
    const blob = new Blob([JSON.stringify(draft, null, 2)], {
      type: 'application/json',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = buildConfigBackupFilename();
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    if (!f) return;
    const r = new FileReader();
    r.onload = async () => {
      try {
        const parsed: unknown = JSON.parse(String(r.result));
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          throw new Error('配置文件必须是有效的 JSON 对象');
        }
        await onRestoreConfig(parsed as AppConfig);
        notify('success', '配置已恢复');
      } catch (err: unknown) {
        notify('error', getErrorMessage(err));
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
        <button type="button" onClick={() => fileRef.current?.click()} className={btnSecondaryCls}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" /> 选择 JSON 文件恢复
        </button>
      </FormRow>
    </div>
  );
}
