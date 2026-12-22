import { useId, useState } from 'react';
import type { FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';
import { RingGauge } from '../../ui/RingGauge';
import { resolveGdriveAccountSummary } from './toolbarHelpers';

interface ToolbarGdriveAccountBarProps {
  activeMedium: FmStorageMedium;
  listing: FmListResp | null;
  readOnly: boolean;
}

export function ToolbarGdriveAccountBar({
  activeMedium,
  listing,
  readOnly,
}: ToolbarGdriveAccountBarProps) {
  const [expanded, setExpanded] = useState(false);
  const detailsPanelId = useId();
  const { accountEmail, accountName, readStreamSummary, writeStreamSummary } =
    resolveGdriveAccountSummary(activeMedium, listing, readOnly);

  const loadPercent = readOnly ? 35 : 75;

  return (
    <div className="px-3.5 py-1.5 border-b border-border-subtle bg-surface-subtle/35 text-[11.5px]">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button
          type="button"
          onClick={() => setExpanded((prev) => !prev)}
          aria-expanded={expanded}
          aria-controls={expanded ? detailsPanelId : undefined}
          title={accountEmail}
          className="inline-flex items-center gap-2 rounded-md border border-border-default bg-surface-card hover:bg-surface-subtle px-2 py-0.5 text-[11.5px] font-mono text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full shrink-0 ${
              readOnly ? 'bg-amber-600 dark:bg-amber-400' : 'bg-emerald-600 dark:bg-emerald-400'
            }`}
          />
          <span className="truncate max-w-[200px] font-sans font-medium text-ink-primary">
            主账号：{accountName}
          </span>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          <span className="truncate max-w-[240px]">{readStreamSummary}</span>
          <RingGauge
            percent={loadPercent}
            size={15}
            strokeWidth={2}
            tone={readOnly ? 'warn' : 'good'}
          />
          <DisclosureChevron expanded={expanded} sizeCls="h-3 w-3" className="text-ink-muted" />
        </button>

        <span className="font-mono text-[11px] text-ink-muted truncate">{writeStreamSummary}</span>
      </div>

      <CollapsiblePanel open={expanded} id={detailsPanelId}>
        <div className="mt-2 pt-2 border-t border-border-subtle flex flex-wrap items-center gap-x-5 gap-y-1 text-[11px] text-ink-muted font-mono">
          <span>凭证：{accountEmail || accountName}</span>
          <span>读流策略：{readStreamSummary}</span>
          <span>写流载体：{writeStreamSummary}</span>
        </div>
      </CollapsiblePanel>
    </div>
  );
}
