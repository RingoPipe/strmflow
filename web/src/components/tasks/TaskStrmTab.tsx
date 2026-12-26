import type { CloudLinkType, StrmMode } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { FieldInput, FieldSelect, FormRow } from '../ui/FormControls';
import { inputCls, selectCls } from '../ui/styles';
import { previewStrmLine } from './taskFormHelpers';
import type { TaskFieldErrors } from './useTaskEditor';

export function TaskStrmTab({
  editing,
  fieldErrors = {},
  onChange,
}: {
  editing: SyncTask;
  fieldErrors?: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
}) {
  return (
    <div className="space-y-1">
      <FormRow label="内容生成模式" required error={fieldErrors.strm_mode}>
        <FieldSelect
          value={editing.strm_mode}
          onChange={(e) => onChange({ ...editing, strm_mode: e.target.value as StrmMode })}
          className={selectCls}
        >
          <option value="local">本地挂载路径</option>
          <option value="cloud">远程直链 URL</option>
        </FieldSelect>
      </FormRow>
      {editing.strm_mode === 'cloud' && (
        <>
          <FormRow label="直链协议类型">
            <FieldSelect
              value={editing.cloud_link_type}
              onChange={(e) =>
                onChange({
                  ...editing,
                  cloud_link_type: e.target.value as CloudLinkType,
                })
              }
              className={selectCls}
            >
              <option value="cd2">CloudDrive2</option>
              <option value="alist">Alist / OpenList (/d/...)</option>
              <option value="fastemby_redia">FastEmby / Redia</option>
              <option value="custom">自定义前缀拼接</option>
            </FieldSelect>
          </FormRow>
          <FormRow label="服务地址 (Base URL)" required error={fieldErrors.cloud_base_url}>
            <FieldInput
              value={editing.cloud_base_url}
              onChange={(e) => onChange({ ...editing, cloud_base_url: e.target.value })}
              placeholder="http://192.168.1.10:5244"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="附加路径或参数">
            <FieldInput
              value={editing.cloud_url_suffix}
              onChange={(e) => onChange({ ...editing, cloud_url_suffix: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="剥离网盘前缀" tip="拼接 URL 前从云端路径开头剥离的字符串">
            <FieldInput
              value={editing.strm_strip_prefix}
              onChange={(e) => onChange({ ...editing, strm_strip_prefix: e.target.value })}
              placeholder="可选，如 /my-drive"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </>
      )}
      <FormRow label="输出示例" fullWidth group>
        <div className="rounded-md bg-surface-subtle dark:bg-surface-canvas border border-border-default px-3 py-2 font-mono text-xs text-ink-primary dark:text-emerald-400 break-all">
          {previewStrmLine(editing)}
        </div>
      </FormRow>
    </div>
  );
}
