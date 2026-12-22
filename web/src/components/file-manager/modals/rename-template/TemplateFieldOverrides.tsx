import { RotateCcw } from 'lucide-react';
import { FieldInput, FormField } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import type { RenameFieldMeta } from '../renameTemplateHelpers';

export function TemplateFieldOverrides({
  activeFields,
  fieldOverrides,
  hasAnyOverride,
  hasEpisodeOrIndex,
  epOffset,
  epPad,
  onChangeOverrides,
  onChangeEpOffset,
  onChangeEpPad,
}: {
  activeFields: RenameFieldMeta[];
  fieldOverrides: Record<string, string>;
  hasAnyOverride: boolean;
  hasEpisodeOrIndex: boolean;
  epOffset: number;
  epPad: number;
  onChangeOverrides: (next: Record<string, string>) => void;
  onChangeEpOffset: (next: number) => void;
  onChangeEpPad: (next: number) => void;
}) {
  const setOverride = (key: string, val: string) => {
    onChangeOverrides({ ...fieldOverrides, [key]: val });
  };

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="text-xs font-medium text-slate-700 dark:text-zinc-200">
          变量参数补充 / 覆盖
          <span className="ml-2 font-normal text-[11px] text-ink-muted">
            留空 = 自动识别原文件名；填写后统一补充或覆盖本批文件
          </span>
        </div>
        {hasAnyOverride && (
          <button
            type="button"
            onClick={() => onChangeOverrides({})}
            className="inline-flex items-center justify-center gap-1 text-xs text-ink-muted hover:text-slate-800 dark:hover:text-zinc-100 max-lg:min-h-[44px] max-lg:min-w-[44px]"
          >
            <RotateCcw className="h-3 w-3" aria-hidden="true" />
            清空手动值
          </button>
        )}
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
        {activeFields.map((field) => (
          <FormField key={field.key} label={field.label}>
            <FieldInput
              value={fieldOverrides[field.key] ?? ''}
              onChange={(e) => setOverride(field.key, e.target.value)}
              placeholder={field.placeholder}
              className={inputCls}
            />
          </FormField>
        ))}

        {hasEpisodeOrIndex && (
          <div className="grid grid-cols-2 gap-2">
            <FormField label="集数偏移">
              <FieldInput
                type="number"
                value={epOffset}
                onChange={(e) => onChangeEpOffset(Number(e.target.value))}
                className={inputCls}
              />
            </FormField>
            <FormField label="补零位数">
              <FieldInput
                type="number"
                min={1}
                max={4}
                value={epPad}
                onChange={(e) => onChangeEpPad(Number(e.target.value))}
                className={inputCls}
              />
            </FormField>
          </div>
        )}
      </div>
    </div>
  );
}
