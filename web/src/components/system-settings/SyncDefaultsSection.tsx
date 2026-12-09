import type { CloudLinkType, StrmDefaultsConfig, StrmMode } from '../../types';
import { FieldInput, FieldSelect, FormRow, inputCls, selectCls } from '../UiPrimitives';

interface SyncDefaultsSectionProps {
  defs: StrmDefaultsConfig;
  onPatchDefs: (patch: Partial<StrmDefaultsConfig>) => void;
}

export function SyncDefaultsSection({ defs, onPatchDefs }: SyncDefaultsSectionProps) {
  return (
    <div className="max-w-2xl space-y-1">
      <FormRow label="默认输出根目录" tip="新建同步任务时自动填入的输出根目录">
        <FieldInput
          value={defs.default_strm_output_root}
          onChange={(e) => onPatchDefs({ default_strm_output_root: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="默认 STRM 模式">
        <FieldSelect
          value={defs.default_strm_mode}
          onChange={(e) => onPatchDefs({ default_strm_mode: e.target.value as StrmMode })}
          className={selectCls}
        >
          <option value="cloud">远程直链 URL</option>
          <option value="local">本地挂载路径</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="默认直链协议">
        <FieldSelect
          value={defs.default_cloud_link_type}
          onChange={(e) =>
            onPatchDefs({ default_cloud_link_type: e.target.value as CloudLinkType })
          }
          className={selectCls}
        >
          <option value="cd2">CloudDrive2</option>
          <option value="alist">Alist / OpenList</option>
          <option value="fastemby_redia">FastEmby / Redia</option>
          <option value="custom">自定义</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="默认直链 Base URL">
        <FieldInput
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
          value={defs.default_min_video_size_mb}
          onChange={(e) => onPatchDefs({ default_min_video_size_mb: Number(e.target.value) || 0 })}
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
    </div>
  );
}
