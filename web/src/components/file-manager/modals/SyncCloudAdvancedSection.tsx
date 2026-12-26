import { useId } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { SyncCloudAdvancedFields } from './sync-cloud-advanced/SyncCloudAdvancedFields';
import { SyncCloudResultPanel } from './sync-cloud-advanced/SyncCloudResultPanel';
import type { SyncCloudAdvancedSectionProps } from './sync-cloud-advanced/types';

export function SyncCloudAdvancedSection({
  state,
  setField,
  toggleAdvanced,
}: SyncCloudAdvancedSectionProps) {
  const advancedPanelId = useId();

  return (
    <>
      <div className="rounded-lg border border-border-subtle overflow-hidden">
        <DisclosureButton
          expanded={state.showAdvanced}
          controlsId={advancedPanelId}
          onClick={toggleAdvanced}
          className="w-full flex items-center justify-between px-3.5 py-2.5 bg-surface-subtle/70 text-xs font-medium text-slate-700 dark:text-zinc-300 hover:bg-surface-subtle/70 transition-colors"
        >
          <span className="inline-flex items-center gap-1.5">
            <SlidersHorizontal className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
            高级 STRM 与过滤参数（模式、链接格式、扩展名、最小体积、排除词）
          </span>
          <DisclosureChevron expanded={state.showAdvanced} />
        </DisclosureButton>

        <CollapsiblePanel open={state.showAdvanced} id={advancedPanelId}>
          <SyncCloudAdvancedFields state={state} setField={setField} />
        </CollapsiblePanel>
      </div>

      {state.result && <SyncCloudResultPanel result={state.result} />}
    </>
  );
}
