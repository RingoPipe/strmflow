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
import { computeMetaDownloadPolicy, formatCarrierCaption } from './streamPolicyHelpers';
import type { MetaDownloadStreamPolicyProps } from './streamPolicyTypes';

interface MetaDownloadPolicySectionProps extends MetaDownloadStreamPolicyProps {
  capOpen: boolean;
  onToggleCap: () => void;
}

export function MetaDownloadPolicySection({
  label,
  tip,
  carrier,
  isLocalMount,
  streams,
  streamCap,
  onStreamsChange,
  onStreamCapChange,
  capOpen,
  onToggleCap,
}: MetaDownloadPolicySectionProps) {
  const { recCap, hardCap, hasCustomCap, effCap, isAuto, autoEff, activeStreams, warningText } =
    computeMetaDownloadPolicy({
      carrier,
      isLocalMount,
      streams,
      streamCap,
    });
  const capPanelId = useId();

  return (
    <FormRow label={label} tip={tip} group>
      <div className="space-y-2">
        <StreamModeHeader
          autoLabel="自动适配"
          isManual={!isAuto}
          onSelectAuto={() => onStreamsChange(0)}
          onSelectManual={() => onStreamsChange(isAuto ? autoEff : streams)}
          showCapToggle={!isLocalMount}
          capOpen={capOpen}
          capControlsId={capPanelId}
          onToggleCap={onToggleCap}
        />

        {isAuto ? (
          <div className="text-[13px] text-slate-700 dark:text-zinc-200">
            当前自动 <span className="font-mono font-medium">{autoEff}</span> 流
            {!isLocalMount && (
              <>
                {' '}
                · 均摊{' '}
                <span className="font-mono font-medium">
                  {formatPerAccountLoad(activeStreams, carrier.accountCount)}
                </span>
              </>
            )}
          </div>
        ) : (
          <ManualStreamInput
            ariaLabel="手动指定下载流数"
            value={streams}
            effCap={effCap}
            perAccountLoad={
              isLocalMount ? undefined : formatPerAccountLoad(activeStreams, carrier.accountCount)
            }
            onChange={onStreamsChange}
          />
        )}

        {!isLocalMount && (
          <CollapsiblePanel open={capOpen} id={capPanelId} className="!mt-0">
            <div className="pt-2">
              <CustomStreamCapSection
                checkboxLabel="自定义下载流上限"
                inputAriaLabel="自定义下载流上限"
                hasCustomCap={hasCustomCap}
                streamCap={streamCap}
                recCap={recCap}
                hardCap={hardCap}
                onStreamCapChange={onStreamCapChange}
              />
            </div>
          </CollapsiblePanel>
        )}

        <StreamPolicyWarning text={warningText} />

        <div className="text-xs text-ink-muted">
          {isLocalMount ? (
            '本地挂载复制默认 4 流，切至 Google Drive API 可按载体并发'
          ) : (
            <>
              载体：{formatCarrierCaption(carrier)} · 推荐上限{' '}
              <span className="font-mono">{recCap}</span> 流
            </>
          )}
        </div>
      </div>
    </FormRow>
  );
}
