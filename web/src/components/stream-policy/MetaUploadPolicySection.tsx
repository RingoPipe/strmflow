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
import { computeMetaUploadPolicy } from './streamPolicyHelpers';
import type { MetaUploadStreamPolicyProps } from './streamPolicyTypes';

interface MetaUploadPolicySectionProps extends MetaUploadStreamPolicyProps {
  capOpen: boolean;
  onToggleCap: () => void;
}

export function MetaUploadPolicySection({
  label,
  tip,
  writableCount,
  streams,
  streamCap,
  onStreamsChange,
  onStreamCapChange,
  capOpen,
  onToggleCap,
}: MetaUploadPolicySectionProps) {
  const {
    effN,
    recCap,
    hardCap,
    hasCustomCap,
    effCap,
    isAuto,
    autoEff,
    activeStreams,
    warningText,
  } = computeMetaUploadPolicy({
    writableCount,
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
          capOpen={capOpen}
          capControlsId={capPanelId}
          onToggleCap={onToggleCap}
        />

        {isAuto ? (
          <div className="text-[13px] text-slate-700 dark:text-zinc-200">
            当前自动 <span className="font-mono font-medium">{autoEff}</span> 流 · 均摊{' '}
            <span className="font-mono font-medium">
              {formatPerAccountLoad(activeStreams, effN)}
            </span>
          </div>
        ) : (
          <ManualStreamInput
            ariaLabel="手动指定上传流数"
            value={streams}
            effCap={effCap}
            perAccountLoad={formatPerAccountLoad(activeStreams, effN)}
            onChange={onStreamsChange}
          />
        )}

        <CollapsiblePanel open={capOpen} id={capPanelId} className="!mt-0">
          <div className="pt-2">
            <CustomStreamCapSection
              checkboxLabel="自定义上传流上限"
              inputAriaLabel="自定义上传流上限"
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
          可写载体：约 <span className="font-mono">{effN}</span> 个账号 · 推荐上限{' '}
          <span className="font-mono">{recCap}</span> 流
        </div>
      </div>
    </FormRow>
  );
}
