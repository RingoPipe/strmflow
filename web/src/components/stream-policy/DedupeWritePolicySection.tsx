import { useId } from 'react';
import { formatPerAccountLoad } from '../../utils/streamCalibration';
import { CollapsiblePanel } from '../ui/CollapsiblePanel';
import { FormRow } from '../ui/FormControls';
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
  const capPanelId = useId();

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
          capControlsId={capPanelId}
          onToggleCap={onToggleCap}
        />

        {isAuto ? (
          <div className="text-[13px] text-ink-primary">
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

        <CollapsiblePanel open={capOpen} id={capPanelId} className="!mt-0">
          <div className="flex flex-wrap items-center gap-2 pt-2.5 text-xs text-ink-secondary">
            <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={allowOverCap}
                onChange={(e) => onAllowOverCapChange(e.target.checked)}
                className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400 h-3.5 w-3.5"
              />
              <span>允许超过推荐上限（最高 {hardWriteCap} 流）</span>
            </label>
          </div>
        </CollapsiblePanel>

        <StreamPolicyWarning text={warningText} />

        <div
          role={!warningText && writeBlocked ? 'status' : undefined}
          className={`text-xs ${writeBlocked ? 'text-ink-warning' : 'text-ink-muted'}`}
        >
          {writeSourceDesc} · 推荐上限 <span className="font-mono">{recWriteCap}</span> 流
        </div>
      </div>
    </FormRow>
  );
}
