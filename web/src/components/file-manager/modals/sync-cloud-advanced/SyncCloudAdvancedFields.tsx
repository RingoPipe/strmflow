import type { StrmMode } from '../../../../types/config';
import { FieldInput, FieldSelect, FormField } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import { SyncCloudLinkFields } from './SyncCloudLinkFields';
import type { SyncCloudAdvancedFieldsProps } from './types';

function isStrmMode(value: string): value is StrmMode {
  return value === 'local' || value === 'cloud';
}

export function SyncCloudAdvancedFields({ state, setField }: SyncCloudAdvancedFieldsProps) {
  return (
    <div className="p-3.5 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 border-t border-border-subtle">
      <FormField label="STRM 模式">
        <FieldSelect
          value={state.strmMode}
          onChange={(e) => {
            if (isStrmMode(e.target.value)) {
              setField('strmMode', e.target.value);
            }
          }}
          className={selectCls}
        >
          <option value="local">本地挂载路径 (local)</option>
          <option value="cloud">云端直链 URL (cloud)</option>
        </FieldSelect>
      </FormField>
      {state.strmMode === 'cloud' && <SyncCloudLinkFields state={state} setField={setField} />}
      <FormField label="最小视频体积 (MB)">
        <FieldInput
          type="number"
          min={0}
          value={state.minVideoSizeMb}
          onChange={(e) => setField('minVideoSizeMb', Number(e.target.value))}
          className={inputCls}
        />
      </FormField>
      <FormField label="路径剥离前缀">
        <FieldInput
          value={state.strmStripPrefix}
          onChange={(e) => setField('strmStripPrefix', e.target.value)}
          placeholder="选填"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormField>
      <FormField label="视频扩展名" className="sm:col-span-2">
        <FieldInput
          value={state.strmExts}
          onChange={(e) => setField('strmExts', e.target.value)}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormField>
      <FormField label="排除关键词（逗号分隔）">
        <FieldInput
          value={state.excludeKeywords}
          onChange={(e) => setField('excludeKeywords', e.target.value)}
          placeholder="sample,trailer"
          className={inputCls}
        />
      </FormField>
      <div className="sm:col-span-2 lg:col-span-3 flex flex-wrap items-center gap-5 pt-1">
        <label className="inline-flex items-center gap-2 text-xs text-ink-secondary cursor-pointer">
          <input
            type="checkbox"
            checked={state.forceOverwriteStrm}
            onChange={(e) => setField('forceOverwriteStrm', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          强制覆盖已存在的同名 STRM
        </label>
        <label className="inline-flex items-center gap-2 text-xs text-ink-secondary cursor-pointer">
          <input
            type="checkbox"
            checked={state.skipBdmv}
            onChange={(e) => setField('skipBdmv', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          跳过 BDMV / DVD 碎片文件
        </label>
      </div>
    </div>
  );
}
