import { useId } from 'react';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { Toolbar } from '../../ui/Layout';
import { btnSecondaryCls } from '../../ui/styles';
import { GcpApiEnableCard } from '../GcpApiEnableCard';

interface SaProvisionToolbarProps {
  clientId: string;
  highlightOrgGroup: boolean;
  gcpApiError: string;
  showHostApiLinks: boolean;
  onToggleHostApiLinks: () => void;
  onDismissHostApiLinks: () => void;
  onOpenAddOAuth: (scopeMode: string) => void;
}

export function SaProvisionToolbar({
  clientId,
  highlightOrgGroup,
  gcpApiError,
  showHostApiLinks,
  onToggleHostApiLinks,
  onDismissHostApiLinks,
  onOpenAddOAuth,
}: SaProvisionToolbarProps) {
  const apiLinksPanelId = useId();
  const showCard = showHostApiLinks && !gcpApiError;

  return (
    <>
      <Toolbar
        left={
          <span className="text-xs text-ink-muted">通过官方 REST API 自动签发 SA 并归入号池</span>
        }
        right={
          <>
            <button
              type="button"
              onClick={() => onOpenAddOAuth('gcp_sa_builder')}
              className={btnSecondaryCls}
            >
              + 授权 GCP 建号账号
            </button>
            <button
              type="button"
              onClick={() => onOpenAddOAuth('org_group_admin')}
              className={btnSecondaryCls}
            >
              + 授权域名群组管理员
            </button>
            <button
              type="button"
              onClick={() => onOpenAddOAuth('readwrite')}
              className={btnSecondaryCls}
            >
              + 授权共享盘管理员
            </button>
            <DisclosureButton
              expanded={showHostApiLinks}
              controlsId={showCard ? apiLinksPanelId : undefined}
              onClick={onToggleHostApiLinks}
              className="inline-flex items-center gap-1 h-9 rounded-md px-2.5 text-xs font-medium text-slate-600 dark:text-zinc-300 hover:bg-surface-subtle transition-colors"
            >
              <span>API 检查</span>
              <DisclosureChevron expanded={showHostApiLinks} sizeCls="h-3.5 w-3.5" />
            </DisclosureButton>
          </>
        }
      />

      <CollapsiblePanel open={showCard} id={apiLinksPanelId} className="!mt-0">
        <div className="pt-4">
          <GcpApiEnableCard
            mode="proactive"
            defaultExpanded
            clientId={clientId}
            highlightOrgGroup={highlightOrgGroup}
            onDismiss={onDismissHostApiLinks}
          />
        </div>
      </CollapsiblePanel>
    </>
  );
}
