import { useId } from 'react';
import type { DriveDedupeOptions } from '../../../types/drives';
import { StreamPolicyField } from '../../stream-policy/StreamPolicyFieldView';
import { FieldInput, FormRow, Switch } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { inputCls, selectCls } from '../../ui/styles';
import {
  DEDUPE_TOGGLE_ITEMS,
  SIZE_MISMATCH_OPTIONS,
  type PoolOptionSummary,
} from './dedupeModalOptions';

interface DriveDedupeOptionsFormProps {
  dedupeOpts: DriveDedupeOptions;
  effectiveWritableCount: number;
  writeSourceDesc: string;
  dedupeWriteBlocked: boolean;
  poolOptionSummaries: PoolOptionSummary[];
  onChangeOptsAndResetReport: (patch: Partial<DriveDedupeOptions>) => void;
  onChangeOpts: (patch: Partial<DriveDedupeOptions>) => void;
}

export function DriveDedupeOptionsForm({
  dedupeOpts,
  effectiveWritableCount,
  writeSourceDesc,
  dedupeWriteBlocked,
  poolOptionSummaries,
  onChangeOptsAndResetReport,
  onChangeOpts,
}: DriveDedupeOptionsFormProps) {
  const idPrefix = useId();

  return (
    <>
      <FormRow label="限定目录前缀（可选）" tip="留空整理整盘，或填写指定子目录路径">
        <FieldInput
          value={dedupeOpts.path_prefix}
          onChange={(e) => onChangeOptsAndResetReport({ path_prefix: e.target.value })}
          placeholder="留空 = 整理整个网盘"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 rounded-lg border border-border-default bg-surface-subtle/60 p-3">
        {DEDUPE_TOGGLE_ITEMS.map((item) => {
          const descId = `${idPrefix}-${item.key}-desc`;
          return (
            <div key={item.key} className="flex items-center justify-between gap-2">
              <div>
                <div className="text-xs font-medium text-ink-primary">{item.title}</div>
                <div id={descId} className="text-[11px] text-ink-muted">
                  {item.desc}
                </div>
              </div>
              <Switch
                checked={dedupeOpts[item.key]}
                ariaLabel={item.title}
                ariaDescribedBy={descId}
                onChange={(v) => onChangeOptsAndResetReport({ [item.key]: v })}
              />
            </div>
          );
        })}
      </div>

      <FormRow
        label="同名但内容/大小不同文件的处理方式"
        tip="先排除 0B 空文件，再按策略保留正常文件"
        group
      >
        <ToggleButtonGroup
          ariaLabel="同名但内容或大小不同文件的处理方式"
          className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2"
        >
          {SIZE_MISMATCH_OPTIONS.map((opt) => {
            const active = dedupeOpts.size_mismatch_policy === opt.value;
            return (
              <ToggleButton
                key={opt.value}
                pressed={active}
                onClick={() => onChangeOptsAndResetReport({ size_mismatch_policy: opt.value })}
                className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                  active
                    ? 'border-ink-primary bg-surface-subtle sf-row-selected'
                    : 'border-border-default hover:border-slate-300'
                }`}
              >
                <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                  {opt.title}
                </div>
                <div className="mt-0.5 text-[11px] text-ink-secondary">{opt.desc}</div>
              </ToggleButton>
            );
          })}
        </ToggleButtonGroup>
      </FormRow>

      <StreamPolicyField
        mode="dedupe_write"
        label="写入流载体与流数"
        tip="选择写入号池并设定并发，需内容管理员权限"
        writableCount={effectiveWritableCount}
        concurrency={dedupeOpts.concurrency ?? 0}
        allowOverCap={Boolean(dedupeOpts.allow_over_cap)}
        writeSourceDesc={writeSourceDesc}
        writeBlocked={dedupeWriteBlocked}
        poolSelector={
          <select
            aria-label="选择写入流载体号池"
            value={dedupeOpts.write_pool_id || ''}
            onChange={(e) => onChangeOptsAndResetReport({ write_pool_id: e.target.value })}
            className={selectCls}
          >
            <option value="">自动选择（优先绑定池内可写内容管理员，否则主账号）</option>
            {poolOptionSummaries.map(({ pool: p, summary: s }) => (
              <option key={p.id} value={p.id}>
                {p.name}（可写 {s.writableReady} / 内容管理员 {s.contentMgrs} / 查看者 {s.viewers} /
                共 {s.total} 号）
              </option>
            ))}
          </select>
        }
        onConcurrencyChange={(next) => onChangeOpts({ concurrency: next })}
        onAllowOverCapChange={(next) => onChangeOpts({ allow_over_cap: next })}
      />
    </>
  );
}
