import { formatPerAccountLoad } from '../../utils/streamCalibration';
import { FormRow } from '../UiPrimitives';
import { ManualStreamInput, StreamModeHeader, StreamPolicyWarning } from './StreamPolicyControls';
import { computeDedupeWritePolicy } from './streamPolicyHelpers';
import type { DedupeWriteStreamPolicyProps } from './streamPolicyTypes';

interface DedupeWritePolicySectionProps extends DedupeWriteStreamPolicyProps {
  capOpen: boolean;
  onToggleCap: () => void;
}

export function DedupeWritePolicySection({
  label,
  tip,
  writableCount,
  concurrency,
  allowOverCap,
  writeSourceDesc,
  writeBlocked,
  poolSelector,
  onConcurrencyChange,
  onAllowOverCapChange,
  capOpen,
  onToggleCap,
}: DedupeWritePolicySectionProps) {
  const {
    effN,
    recWriteCap,
    hardWriteCap,
    autoWrite,
    effWriteCap,
    isAuto,
    activeWrite,
    warningText,
  } = computeDedupeWritePolicy({
    writableCount,
    concurrency,
    allowOverCap,
  });

  return (
    <FormRow label={label} tip={tip} group>
      <div className="space-y-2">
        {poolSelector}
        <StreamModeHeader
          autoLabel="自动适配"
          isManual={!isAuto}
          onSelectAuto={() => onConcurrencyChange(0)}
          onSelectManual={() => onConcurrencyChange(isAuto ? autoWrite : concurrency)}
          capOpen={capOpen}
          onToggleCap={onToggleCap}
        />

        {isAuto ? (
          <div className="text-[13px] text-slate-700 dark:text-zinc-200">
            当前自动 <span className="font-mono font-medium">{autoWrite}</span> 流 · 均摊{' '}
            <span className="font-mono font-medium">{formatPerAccountLoad(activeWrite, effN)}</span>
          </div>
        ) : (
          <ManualStreamInput
            ariaLabel="手动指定写入流数"
            value={concurrency}
            effCap={effWriteCap}
            perAccountLoad={formatPerAccountLoad(activeWrite, effN)}
            onChange={onConcurrencyChange}
          />
        )}

        {capOpen && (
          <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
            <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={allowOverCap}
                onChange={(e) => onAllowOverCapChange(e.target.checked)}
                className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
              />
              <span>允许超过推荐上限（最高 {hardWriteCap} 流）</span>
            </label>
          </div>
        )}

        <StreamPolicyWarning text={warningText} />

        <div
          className={`text-xs ${
            writeBlocked ? 'text-amber-600 dark:text-amber-400' : 'text-ink-muted'
          }`}
        >
          {writeSourceDesc} · 推荐上限 <span className="font-mono">{recWriteCap}</span> 流
        </div>
      </div>
    </FormRow>
  );
}
