import type { CloudLinkType } from '../../../../types/config';
import { FieldInput, FieldSelect, FormField } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import type { SyncCloudLinkFieldsProps } from './types';

export function SyncCloudLinkFields({ state, setField }: SyncCloudLinkFieldsProps) {
  return (
    <>
      <FormField label="直链格式">
        <FieldSelect
          value={state.cloudLinkType}
          onChange={(e) => setField('cloudLinkType', e.target.value as CloudLinkType)}
          className={selectCls}
        >
          <option value="cd2">CloudDrive2</option>
          <option value="alist">AList</option>
          <option value="fastemby_redia">FastEmby / Redia</option>
          <option value="custom">自定义</option>
        </FieldSelect>
      </FormField>
      <FormField label="直链基础 URL">
        <FieldInput
          value={state.cloudBaseUrl}
          onChange={(e) => setField('cloudBaseUrl', e.target.value)}
          placeholder="http://127.0.0.1:19798/static/..."
          className={`${inputCls} font-mono text-xs`}
        />
      </FormField>
      <FormField label="URL 后缀参数">
        <FieldInput
          value={state.cloudUrlSuffix}
          onChange={(e) => setField('cloudUrlSuffix', e.target.value)}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormField>
    </>
  );
}
