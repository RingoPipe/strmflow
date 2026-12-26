import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import { resolveCarrierSummary } from '../../utils/streamCalibration';
import { StreamPolicyField } from '../stream-policy/StreamPolicyFieldView';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { inputCls } from '../ui/styles';
import { countWritableAccountsForDrive } from './taskFormHelpers';
import type { TaskFieldErrors } from './taskValidation';

function parseNonNegativeInt(raw: string): number {
  const parsed = Number(raw);
  if (!Number.isFinite(parsed) || parsed <= 0) return 0;
  return Math.floor(parsed);
}

export function TaskScheduleTab({
  editing,
  drives,
  pools,
  accounts,
  fieldErrors = {},
  onChange,
}: {
  editing: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  fieldErrors?: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
}) {
  const drv = drives.find((d) => d.drive_id === editing.drive_id);
  const carrier = resolveCarrierSummary(drv?.pool_id, drv?.account_id, pools, accounts);
  const writableN = Math.max(1, countWritableAccountsForDrive(drv, pools, accounts));

  return (
    <div className="space-y-1">
      <FormRow label="实时 Webhook 触发" tip="收到网盘 Push 变更时自动增量同步">
        <div className="pt-1">
          <Switch
            checked={editing.realtime_webhook_enabled}
            onChange={(v) => onChange({ ...editing, realtime_webhook_enabled: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="增量轮询间隔 (秒)"
        tip="填 0 停用定时轮询；推荐 180 ~ 600"
        error={fieldErrors.poll_interval_seconds}
      >
        <FieldInput
          type="number"
          min={0}
          step={1}
          value={editing.poll_interval_seconds}
          onChange={(e) =>
            onChange({
              ...editing,
              poll_interval_seconds: parseNonNegativeInt(e.target.value),
            })
          }
          className={`${inputCls} font-mono text-xs w-44`}
        />
      </FormRow>
      <FormRow
        label="定期全量对账 (小时)"
        tip="填 0 停用定期全量比对"
        error={fieldErrors.full_sync_interval_hours}
      >
        <FieldInput
          type="number"
          min={0}
          step={1}
          value={editing.full_sync_interval_hours}
          onChange={(e) =>
            onChange({
              ...editing,
              full_sync_interval_hours: parseNonNegativeInt(e.target.value),
            })
          }
          className={`${inputCls} font-mono text-xs w-44`}
        />
      </FormRow>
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
      <StreamPolicyField
        mode="meta_stream"
        direction="upload"
        label="元数据上传流"
        tip="控制本地元数据回传云端的写入并发流数"
        writableCount={writableN}
        streams={editing.meta_upload_streams || 0}
        streamCap={editing.meta_upload_cap || 0}
        onStreamsChange={(next) => onChange({ ...editing, meta_upload_streams: next })}
        onStreamCapChange={(next) => onChange({ ...editing, meta_upload_cap: next })}
      />
    </div>
  );
}
