import React, { useRef } from 'react';
import { AlertTriangle, Download, Upload } from 'lucide-react';
import type { AppConfig } from '../../types';
import { FormRow, btnSecondaryCls } from '../UiPrimitives';
import { getErrorMessage } from '../../utils/error';
import { buildConfigBackupFilename } from './systemSettingsHelpers';
import type { SettingsNotifyFn } from './systemSettingsTypes';

interface BackupRestoreSectionProps {
  draft: AppConfig;
  onRestoreConfig: (parsed: AppConfig) => Promise<void>;
  notify: SettingsNotifyFn;
}

export function BackupRestoreSection({
  draft,
  onRestoreConfig,
  notify,
}: BackupRestoreSectionProps) {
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
        const parsed = JSON.parse(String(r.result)) as AppConfig;
        await onRestoreConfig(parsed);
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
      <div className="flex items-start gap-2.5 rounded-md border border-amber-200 dark:border-amber-900/70 bg-amber-50/70 dark:bg-amber-950/30 px-3.5 py-2.5 text-xs text-amber-800 dark:text-amber-300 leading-relaxed">
        <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400" />
        <div>
          <div className="font-medium mb-0.5">安全提示：导出配置不包含敏感密钥</div>
          <div>
            出于安全考虑，导出的 JSON 配置文件会自动移除所有密码、API Key、Bot Token、Webhook
            密钥及敏感请求头。在当前实例导入恢复时，留空的密钥字段会自动保留现有配置；若恢复到全新实例，请在导入后手动重新填写相关凭证。
          </div>
        </div>
      </div>
      <input
        ref={fileRef}
        type="file"
        aria-label="选择 JSON 配置文件"
        accept=".json"
        className="hidden"
        onChange={handleFileChange}
      />
      <FormRow label="导出配置" group>
        <button type="button" onClick={handleExport} className={btnSecondaryCls}>
          <Download className="h-3.5 w-3.5" /> 导出 JSON 配置文件
        </button>
      </FormRow>
      <FormRow label="导入恢复" group>
        <button type="button" onClick={() => fileRef.current?.click()} className={btnSecondaryCls}>
          <Upload className="h-3.5 w-3.5" /> 选择 JSON 文件恢复
        </button>
      </FormRow>
    </div>
  );
}
