import type React from 'react';
import { FolderUp } from 'lucide-react';
import { FieldTextarea, FormRow } from '../../../ui/FormControls';
import { btnSecondaryCls, textareaCls } from '../../../ui/styles';
import { SA_JSON_PLACEHOLDER } from './saImportHelpers';

interface SaJsonSourceSectionProps {
  saText: string;
  saTextError?: string;
  loadedFileCount: number;
  onSaTextChange: (value: string) => void;
  onFilesSelected: (e: React.ChangeEvent<HTMLInputElement>) => Promise<void>;
}

export function SaJsonSourceSection({
  saText,
  saTextError,
  loadedFileCount,
  onSaTextChange,
  onFilesSelected,
}: SaJsonSourceSectionProps) {
  return (
    <>
      <FormRow label="选择 JSON 文件" tip="支持多选 .json 文件本地合并导入" group>
        <div className="flex flex-wrap items-center gap-2.5">
          <label className={`${btnSecondaryCls} cursor-pointer`}>
            <FolderUp className="h-3.5 w-3.5" />
            批量选择 .json 文件
            <input
              type="file"
              multiple
              accept=".json,application/json"
              onChange={(e) => void onFilesSelected(e)}
              className="hidden"
            />
          </label>
          {loadedFileCount > 0 && (
            <span className="text-xs text-ink-info font-medium">
              已载入 {loadedFileCount} 个文件
            </span>
          )}
        </div>
      </FormRow>

      <FormRow
        label="SA JSON 内容"
        required
        error={saTextError}
        tip="支持单对象、数组或多段 JSON"
        extra="导入前自动校验私钥格式。"
      >
        <FieldTextarea
          rows={7}
          value={saText}
          onChange={(e) => onSaTextChange(e.target.value)}
          placeholder={SA_JSON_PLACEHOLDER}
          className={`${textareaCls} font-mono text-xs`}
        />
      </FormRow>
    </>
  );
}
