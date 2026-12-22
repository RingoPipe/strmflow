import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type {
  MetaConflictPolicy,
  MetaDownloadSource,
  MetaLocalOnlyPolicy,
} from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import { resolveCarrierSummary } from '../../utils/streamCalibration';
import { StreamPolicyField } from '../stream-policy/StreamPolicyFieldView';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../ui/styles';

export function TaskMetaTab({
  editing,
  drives,
  pools,
  accounts,
  onChange,
}: {
  editing: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  onChange: (next: SyncTask) => void;
}) {
  const drv = drives.find((d) => d.drive_id === editing.drive_id);
  const carrier = resolveCarrierSummary(drv?.pool_id, drv?.account_id, pools, accounts);
  const canDownloadMeta =
    editing.download_missing_meta ||
    editing.conflict_policy === 'cloud_overwrite' ||
    editing.conflict_policy === 'newer_wins';

  return (
    <div className="space-y-1">
      <FormRow label="快速预设" fullWidth group>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            onClick={() =>
              onChange({
                ...editing,
                download_missing_meta: true,
                conflict_policy: 'keep_local',
                local_only_policy: 'keep_local',
              })
            }
            className={btnSecondaryCls}
          >
            本地优先 (默认)
          </button>
          <button
            type="button"
            onClick={() =>
              onChange({
                ...editing,
                download_missing_meta: true,
                conflict_policy: 'cloud_overwrite',
                local_only_policy: 'delete_local',
              })
            }
            className={btnSecondaryCls}
          >
            对齐网盘
          </button>
          <button
            type="button"
            onClick={() =>
              onChange({
                ...editing,
                download_missing_meta: true,
                conflict_policy: 'local_upload',
                local_only_policy: 'upload_to_cloud',
              })
            }
            className={btnSecondaryCls}
          >
            双向回传
          </button>
          <button
            type="button"
            onClick={() =>
              onChange({
                ...editing,
                download_missing_meta: false,
                conflict_policy: 'keep_local',
                local_only_policy: 'keep_local',
              })
            }
            className={btnSecondaryCls}
          >
            仅 STRM (不拉元数据)
          </button>
        </div>
      </FormRow>
      <FormRow label="缺失补齐方式" tip="网盘有元数据而本地没有时的获取方式">
        <FieldSelect
          value={editing.download_missing_meta ? editing.meta_download_source : 'off'}
          onChange={(e) => {
            if (e.target.value === 'off') {
              onChange({ ...editing, download_missing_meta: false });
            } else {
              onChange({
                ...editing,
                download_missing_meta: true,
                meta_download_source: e.target.value as MetaDownloadSource,
              });
            }
          }}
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
                  max_meta_size_mb: Math.max(0, Number(e.target.value) || 0),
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
      <FormRow label="差异冲突处理" tip="本地与网盘同名元数据内容不一致时的策略">
        <FieldSelect
          value={editing.conflict_policy}
          onChange={(e) =>
            onChange({
              ...editing,
              conflict_policy: e.target.value as MetaConflictPolicy,
            })
          }
          className={selectCls}
        >
          <option value="keep_local">保留本地文件</option>
          <option value="cloud_overwrite">以网盘覆盖本地</option>
          <option value="newer_wins">保留修改时间较新者</option>
          <option value="local_upload">保留本地并上传覆盖网盘</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="本地独有元数据" tip="视频存在但仅本地有元数据时的处理策略">
        <FieldSelect
          value={editing.local_only_policy}
          onChange={(e) =>
            onChange({
              ...editing,
              local_only_policy: e.target.value as MetaLocalOnlyPolicy,
            })
          }
          className={selectCls}
        >
          <option value="keep_local">保留本地</option>
          <option value="keep_unless_cloud_deleted">仅网盘显式删除时跟随清理</option>
          <option value="delete_local">删除本地</option>
          <option value="upload_to_cloud">上传至网盘</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="元数据扩展名" fullWidth>
        <FieldInput
          value={editing.meta_exts}
          onChange={(e) => onChange({ ...editing, meta_exts: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="允许上传后缀" fullWidth>
        <FieldInput
          value={editing.upload_meta_whitelist}
          onChange={(e) => onChange({ ...editing, upload_meta_whitelist: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
    </div>
  );
}
