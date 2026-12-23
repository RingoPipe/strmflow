import type { SyncTask } from '../../../types/tasks';
import type { CarrierSummary } from '../../../utils/streamCalibration';
import { StreamPolicyField } from '../../stream-policy/StreamPolicyFieldView';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import {
  applyMetaDownloadSourceChange,
  canDownloadTaskMeta,
  normalizeMaxMetaSizeMb,
} from './taskMetaPresets';

interface TaskMetaDownloadSectionProps {
  editing: SyncTask;
  carrier: CarrierSummary;
  onChange: (next: SyncTask) => void;
}

export function TaskMetaDownloadSection({
  editing,
  carrier,
  onChange,
}: TaskMetaDownloadSectionProps) {
  const canDownloadMeta = canDownloadTaskMeta(editing);

  return (
    <>
      <FormRow label="缺失补齐方式" tip="网盘有元数据而本地没有时的获取方式">
        <FieldSelect
          value={editing.download_missing_meta ? editing.meta_download_source : 'off'}
          onChange={(e) => onChange(applyMetaDownloadSourceChange(editing, e.target.value))}
          className={selectCls}
        >
          <option value="drive_api">Google Drive API 下载</option>
          <option value="local_mount">从本地挂载目录复制</option>
          <option value="off">关闭</option>
        </FieldSelect>
      </FormRow>
      {editing.download_missing_meta && (
        <StreamPolicyField
          mode="meta_stream"
          direction="download"
          label="元数据下载流"
          tip="控制云端元数据下载并发，与上传流独立"
          carrier={carrier}
          isLocalMount={editing.meta_download_source === 'local_mount'}
          streams={editing.num_threads || 0}
          streamCap={editing.meta_download_cap || 0}
          onStreamsChange={(next) => onChange({ ...editing, num_threads: next })}
          onStreamCapChange={(next) => onChange({ ...editing, meta_download_cap: next })}
        />
      )}
      {canDownloadMeta && (
        <>
          <FormRow
            label="元数据单文件上限 (MB)"
            tip="超过该体积的元数据将自动跳过（0 = 不限制，默认 100 MB），防止误下数 GB 外挂音轨撑爆磁盘"
          >
            <FieldInput
              type="number"
              min={0}
              value={editing.max_meta_size_mb ?? 100}
              onChange={(e) =>
                onChange({
                  ...editing,
                  max_meta_size_mb: normalizeMaxMetaSizeMb(e.target.value),
                })
              }
              className={`${inputCls} font-mono text-xs w-44`}
            />
          </FormRow>
          {(editing.max_meta_size_mb ?? 100) > 0 && (
            <FormRow
              label="超大元数据待办提醒"
              tip="开启：超限文件挂起至仪表盘「需要处理」，可勾选流式拉取或忽略；关闭：默认静默全忽略且不再提醒"
            >
              <div className="pt-1">
                <Switch
                  checked={editing.oversized_meta_approval_enabled ?? true}
                  onChange={(v) => onChange({ ...editing, oversized_meta_approval_enabled: v })}
                />
              </div>
            </FormRow>
          )}
        </>
      )}
    </>
  );
}
