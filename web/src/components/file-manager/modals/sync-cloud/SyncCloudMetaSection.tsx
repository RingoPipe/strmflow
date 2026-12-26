import type { MetaConflictPolicy, MetaDownloadSource } from '../../../../types/config';
import { FieldInput, FieldSelect, FormField } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import type { SyncCloudFormFields, SyncCloudState } from '../useSyncCloudModal';

function isMetaConflictPolicy(value: string): value is MetaConflictPolicy {
  return (
    value === 'keep_local' ||
    value === 'cloud_overwrite' ||
    value === 'newer_wins' ||
    value === 'local_upload'
  );
}

function isMetaDownloadSource(value: string): value is MetaDownloadSource {
  return value === 'drive_api' || value === 'local_mount';
}

export function SyncCloudMetaSection({
  state,
  setField,
}: {
  state: SyncCloudState;
  setField: <K extends keyof SyncCloudFormFields>(field: K, value: SyncCloudFormFields[K]) => void;
}) {
  const showUploadWhitelist =
    state.conflictPolicy === 'local_upload' || state.conflictPolicy === 'newer_wins';

  return (
    <div className="rounded-lg border border-border-subtle p-3.5 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="text-xs font-semibold text-ink-primary">
          元数据处理策略（NFO / 海报 / 字幕）
        </div>
        <label className="inline-flex items-center gap-2 text-xs font-medium text-ink-secondary cursor-pointer">
          <input
            type="checkbox"
            checked={state.downloadMeta}
            onChange={(e) => setField('downloadMeta', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          启用元数据同步
        </label>
      </div>

      {state.downloadMeta && (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
          <FormField label="本地与云端冲突策略">
            <FieldSelect
              value={state.conflictPolicy}
              onChange={(e) => {
                if (isMetaConflictPolicy(e.target.value)) {
                  setField('conflictPolicy', e.target.value);
                }
              }}
              className={selectCls}
            >
              <option value="keep_local">保留本地（仅补全本地缺失项）</option>
              <option value="cloud_overwrite">云端覆盖本地（以网盘最新版本为准）</option>
              <option value="newer_wins">按修改时间较新者胜出</option>
              <option value="local_upload">本地覆盖回传云端（需账号非只读）</option>
            </FieldSelect>
          </FormField>
          <FormField label="元数据下载来源">
            <FieldSelect
              value={state.metaSource}
              onChange={(e) => {
                if (isMetaDownloadSource(e.target.value)) {
                  setField('metaSource', e.target.value);
                }
              }}
              className={selectCls}
            >
              <option value="drive_api">Google Drive API 直下（支持多 SA 并发）</option>
              <option value="local_mount">本地挂载目录拷贝（省 API 配额）</option>
            </FieldSelect>
          </FormField>
          {state.metaSource === 'drive_api' && (
            <FormField label="元数据 API 并发数" className="sm:col-span-2">
              <div className="flex flex-wrap items-center gap-2.5">
                <FieldInput
                  type="number"
                  min={1}
                  value={state.concurrency}
                  onChange={(e) =>
                    setField('concurrency', Math.max(1, Number(e.target.value) || 1))
                  }
                  className={`${inputCls} w-28 font-mono text-xs`}
                />
                <span className="text-[11px] text-ink-muted">自动调度绑定 SA 号池并发拉取</span>
              </div>
            </FormField>
          )}
          <FormField label="元数据扩展名" className={showUploadWhitelist ? '' : 'sm:col-span-2'}>
            <FieldInput
              value={state.metaExts}
              onChange={(e) => setField('metaExts', e.target.value)}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormField>
          {showUploadWhitelist && (
            <FormField label="允许回传云端白名单">
              <FieldInput
                value={state.uploadWhitelist}
                onChange={(e) => setField('uploadWhitelist', e.target.value)}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormField>
          )}
        </div>
      )}
    </div>
  );
}
