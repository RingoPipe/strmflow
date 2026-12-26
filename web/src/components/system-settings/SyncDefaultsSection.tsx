import type { CloudLinkType, StrmDefaultsConfig, StrmMode } from '../../types/config';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { isSafeHttpUrl } from './systemSettingsHelpers';

interface SyncDefaultsSectionProps {
  defs: StrmDefaultsConfig;
  onPatchDefs: (patch: Partial<StrmDefaultsConfig>) => void;
}

function isStrmMode(value: string): value is StrmMode {
  return value === 'cloud' || value === 'local';
}

function isCloudLinkType(value: string): value is CloudLinkType {
  return value === 'cd2' || value === 'alist' || value === 'fastemby_redia' || value === 'custom';
}

export function SyncDefaultsSection({ defs, onPatchDefs }: SyncDefaultsSectionProps) {
  const outputRootError = !defs.default_strm_output_root?.trim()
    ? '默认输出根目录不能为空'
    : undefined;
  const trimmedBaseUrl = defs.default_cloud_base_url?.trim() || '';
  const cloudBaseUrlError =
    defs.default_strm_mode === 'cloud' && trimmedBaseUrl && !isSafeHttpUrl(trimmedBaseUrl)
      ? '默认直链 Base URL 必须是有效的 http:// 或 https:// URL'
      : undefined;
  const ttlValue = defs.cross_drive_stash_ttl_minutes ?? 15;
  const ttlError =
    !Number.isFinite(ttlValue) || ttlValue < 1 || ttlValue > 120
      ? '跨盘暂存保留时长需在 1–120 分钟之间'
      : undefined;

  return (
    <div className="max-w-2xl space-y-1">
      <FormRow
        label="默认输出根目录"
        tip="新建同步任务时自动填入的输出根目录"
        error={outputRootError}
      >
        <FieldInput
          spellCheck={false}
          value={defs.default_strm_output_root}
          onChange={(e) => onPatchDefs({ default_strm_output_root: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="默认 STRM 模式">
        <FieldSelect
          value={defs.default_strm_mode}
          onChange={(e) => {
            if (isStrmMode(e.target.value)) {
              onPatchDefs({ default_strm_mode: e.target.value });
            }
          }}
          className={selectCls}
        >
          <option value="cloud">远程直链 URL</option>
          <option value="local">本地挂载路径</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="默认直链协议">
        <FieldSelect
          value={defs.default_cloud_link_type}
          onChange={(e) => {
            if (isCloudLinkType(e.target.value)) {
              onPatchDefs({ default_cloud_link_type: e.target.value });
            }
          }}
          className={selectCls}
        >
          <option value="cd2">CloudDrive2</option>
          <option value="alist">Alist / OpenList</option>
          <option value="fastemby_redia">FastEmby / Redia</option>
          <option value="custom">自定义</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="默认直链 Base URL" error={cloudBaseUrlError}>
        <FieldInput
          spellCheck={false}
          value={defs.default_cloud_base_url}
          onChange={(e) => onPatchDefs({ default_cloud_base_url: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="默认视频扩展名">
        <FieldInput
          value={defs.default_strm_exts}
          onChange={(e) => onPatchDefs({ default_strm_exts: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="默认元数据扩展名">
        <FieldInput
          value={defs.default_meta_exts}
          onChange={(e) => onPatchDefs({ default_meta_exts: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="默认排除关键词">
        <FieldInput
          value={defs.default_exclude_keywords}
          onChange={(e) => onPatchDefs({ default_exclude_keywords: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="默认最小体积 (MB)">
        <FieldInput
          type="number"
          min={0}
          value={defs.default_min_video_size_mb}
          onChange={(e) =>
            onPatchDefs({ default_min_video_size_mb: Math.max(0, Number(e.target.value) || 0) })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow
        label="默认元数据上限 (MB)"
        tip="单文件超过此体积将跳过下载；填 0 表示不限制（默认 100 MB）"
      >
        <FieldInput
          type="number"
          min={0}
          value={defs.default_max_meta_size_mb ?? 100}
          onChange={(e) =>
            onPatchDefs({ default_max_meta_size_mb: Math.max(0, Number(e.target.value) || 0) })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow
        label="默认超大元数据待办"
        tip="开启：超上限文件进入待办供勾选拉取或忽略；关闭：默认静默全忽略"
      >
        <div className="pt-1">
          <Switch
            checked={defs.default_oversized_meta_approval_enabled ?? true}
            onChange={(v) => onPatchDefs({ default_oversized_meta_approval_enabled: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="默认删除熔断审批"
        tip="开启：单次删除超阈值挂起至待办；关闭：默认直接全放行删除"
      >
        <div className="pt-1">
          <Switch
            checked={defs.default_circuit_breaker_enabled ?? true}
            onChange={(v) => onPatchDefs({ default_circuit_breaker_enabled: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="网盘移动自动无损迁移"
        tip="在 Google Drive 官方 App 或文件管理跨任务移动视频/目录（支持同盘与跨盘）时，自动无损搬移本地元数据、按目标规则重建 STRM 并豁免熔断"
      >
        <div className="pt-1">
          <Switch
            checked={defs.auto_migrate_cross_task_moves ?? true}
            onChange={(v) => onPatchDefs({ auto_migrate_cross_task_moves: v })}
          />
        </div>
      </FormRow>
      <FormRow label="自动迁移同名元数据策略" tip="目标目录已存在同名 .nfo、海报或字幕时的处理方式">
        <FieldSelect
          value={defs.cross_task_move_conflict_policy ?? 'skip_existing'}
          onChange={(e) => onPatchDefs({ cross_task_move_conflict_policy: e.target.value })}
          className={selectCls}
        >
          <option value="skip_existing">保留目标已有（跳过）</option>
          <option value="keep_newer">保留较新文件</option>
          <option value="overwrite">覆盖目标文件</option>
        </FieldSelect>
      </FormRow>
      <FormRow
        label="跨盘暂存保留时长 (分钟)"
        tip="跨不同网盘移动且源盘先触发增量同步时，本地元数据暂存等待目标盘自动认领的最长时长（1–120 分钟，默认 15 分钟）"
        error={ttlError}
      >
        <FieldInput
          type="number"
          min={1}
          max={120}
          value={ttlValue}
          onChange={(e) => {
            const raw = Number(e.target.value);
            const next = Number.isFinite(raw) ? Math.min(120, Math.max(0, Math.round(raw))) : 0;
            onPatchDefs({ cross_drive_stash_ttl_minutes: next });
          }}
          onBlur={() => {
            const cur = defs.cross_drive_stash_ttl_minutes ?? 15;
            if (cur < 1) {
              onPatchDefs({ cross_drive_stash_ttl_minutes: 15 });
            }
          }}
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow
        label="全局 TMDB API Key"
        tip="用于「媒体迁移」海报墙与 TMDB 默认季/剧集组完结判定（支持 v3 Key 或 v4 Bearer Token）；留空时自动复用 Telegram 通知中已配置的 TMDB Key"
      >
        <div className="flex flex-wrap items-center gap-2">
          <FieldInput
            type="password"
            autoComplete="off"
            spellCheck={false}
            value={defs.tmdb_api_key ?? ''}
            onChange={(e) =>
              onPatchDefs({
                tmdb_api_key: e.target.value,
                clear_tmdb_api_key: false,
              })
            }
            placeholder="留空自动复用 Telegram 的 TMDB Key"
            className={`${inputCls} font-mono text-xs flex-1 min-w-[200px]`}
          />
          <button
            type="button"
            onClick={() => onPatchDefs({ tmdb_api_key: '', clear_tmdb_api_key: true })}
            className={btnSecondaryCls}
          >
            清空 Key
          </button>
        </div>
      </FormRow>
      <FormRow
        label="TMDB / Bangumi 走代理"
        tip="复用「Google 全局设置」中的代理地址拉取 TMDB 剧集组与 Bangumi 番剧元数据"
      >
        <div className="pt-1">
          <Switch
            checked={defs.tmdb_use_google_proxy ?? true}
            onChange={(v) => onPatchDefs({ tmdb_use_google_proxy: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="启用 Bangumi 番剧补全"
        tip="免 Key 调用 Bangumi 开放 API 为动漫条目补全单季集数与放送日期，并允许在详情抽屉切换"
      >
        <div className="pt-1">
          <Switch
            checked={defs.enable_bangumi_fallback ?? true}
            onChange={(v) => onPatchDefs({ enable_bangumi_fallback: v })}
          />
        </div>
      </FormRow>
    </div>
  );
}
