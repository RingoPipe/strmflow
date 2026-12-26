import { useId } from 'react';
import { formatPerAccountLoad } from '../../utils/streamCalibration';
import { CollapsiblePanel } from '../ui/CollapsiblePanel';
import { FormRow } from '../ui/FormControls';
import {
  CustomStreamCapSection,
  ManualStreamInput,
  StreamModeHeader,
  StreamPolicyWarning,
} from './StreamPolicyControls';
import { computeTreePullPolicy, formatCarrierCaption } from './streamPolicyHelpers';
import type { TreePullStreamPolicyProps } from './streamPolicyTypes';

const inlineActionBtnCls =
  'h-7 px-2.5 rounded-md border border-control-border bg-surface-card hover:bg-surface-subtle disabled:opacity-50 text-xs font-medium text-ink-primary transition-colors shrink-0';

interface TreePullPolicySectionProps extends TreePullStreamPolicyProps {
  capOpen: boolean;
  onToggleCap: () => void;
}

export function TreePullPolicySection({
  label,
  tip,
  carrier,
  concurrencyMode,
  concurrency,
  streamCap,
  calibratedAt,
  totalNodesLabel,
  busy,
  onModeChange,
  onConcurrencyChange,
  onStreamCapChange,
  onResetLock,
  onContinueCalibrate,
  onRecalibrate,
  capOpen,
  onToggleCap,
}: TreePullPolicySectionProps) {
  const {
    recCap,
    hardCap,
    hasCustomCap,
    effCap,
    isManual,
    lockedVal,
    manualVal,
    calAt,
    isFinalized,
    recommendedManual,
    warningText,
  } = computeTreePullPolicy({
    carrier,
    concurrencyMode,
    concurrency,
    streamCap,
    calibratedAt,
  });
  const capPanelId = useId();

  return (
    <FormRow label={label} tip={tip} group>
      <div className="space-y-2">
        <StreamModeHeader
          autoLabel="自动探顶"
          isManual={isManual}
          onSelectAuto={() => onModeChange('auto', recommendedManual)}
          onSelectManual={() => onModeChange('manual', recommendedManual)}
          capOpen={capOpen}
          capControlsId={capPanelId}
          onToggleCap={onToggleCap}
        />

        {!isManual ? (
          <div className="flex flex-wrap items-center justify-between gap-2 text-[13px] text-ink-primary">
            {lockedVal > 0 ? (
              <>
                <div className="min-w-0" title={calAt ? `校对于 ${calAt}` : undefined}>
                  {isFinalized ? (
                    <span>
                      已锁定 <span className="font-mono font-medium">{lockedVal}</span> 流 · 均摊{' '}
                      <span className="font-mono font-medium">
                        {formatPerAccountLoad(lockedVal, carrier.accountCount)}
                      </span>
                    </span>
                  ) : (
                    <span>
                      保底生效 <span className="font-mono font-medium">{lockedVal}</span> 流 · 上限{' '}
                      <span className="font-mono">{effCap}</span> 流 · 均摊{' '}
                      <span className="font-mono font-medium">
                        {formatPerAccountLoad(lockedVal, carrier.accountCount)}
                      </span>
                    </span>
                  )}
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  {!isFinalized && (
                    <button
                      type="button"
                      disabled={busy}
                      aria-busy={busy || undefined}
                      onClick={onContinueCalibrate}
                      className={inlineActionBtnCls}
                    >
                      继续探顶
                    </button>
                  )}
                  <button type="button" onClick={onResetLock} className={inlineActionBtnCls}>
                    重置锁定
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    aria-busy={busy || undefined}
                    onClick={onRecalibrate}
                    className={inlineActionBtnCls}
                  >
                    {isFinalized ? '重新校对' : '从头重校'}
                  </button>
                </div>
              </>
            ) : (
              <div className="text-xs text-ink-secondary">
                待首次探顶 · 最高 <span className="font-mono font-medium">{effCap}</span> 流
              </div>
            )}
          </div>
        ) : (
          <ManualStreamInput
            ariaLabel="手动指定拉取流数"
            value={manualVal}
            effCap={effCap}
            perAccountLoad={formatPerAccountLoad(manualVal, carrier.accountCount)}
            onChange={onConcurrencyChange}
          />
        )}

        <CollapsiblePanel open={capOpen} id={capPanelId} className="!mt-0">
          <div className="pt-2">
            <CustomStreamCapSection
              checkboxLabel="自定义流上限"
              inputAriaLabel="自定义拉取流上限"
              hasCustomCap={hasCustomCap}
              streamCap={streamCap}
              recCap={recCap}
              hardCap={hardCap}
              onStreamCapChange={onStreamCapChange}
            />
          </div>
        </CollapsiblePanel>

        <StreamPolicyWarning text={warningText} />

        <div className="text-xs text-ink-muted">
          载体：{formatCarrierCaption(carrier)} · 推荐上限{' '}
          <span className="font-mono">{recCap}</span> 流
          {totalNodesLabel ? ` · 约 ${totalNodesLabel} 节点` : ''}
        </div>
      </div>
    </FormRow>
  );
}
