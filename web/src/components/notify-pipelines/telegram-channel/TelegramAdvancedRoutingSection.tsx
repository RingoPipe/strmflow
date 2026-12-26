import { memo, useEffect, useId, useState } from 'react';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { Panel } from '../../ui/Layout';
import type { TelegramTemplateEventKey } from '../telegram-templates/templateEngine';
import type { TelegramConfig } from '../types';
import { hasConfiguredAdvancedRouting } from './advanced-routing/advancedRoutingHelpers';
import { TelegramAdvancedDeliveryFields } from './advanced-routing/TelegramAdvancedDeliveryFields';
import { TelegramCategoryRoutesEditor } from './advanced-routing/TelegramCategoryRoutesEditor';

export interface TelegramAdvancedRoutingSectionProps {
  apiBaseUrl: string;
  apiBaseUrlError?: string;
  messageThreadId: number | null | undefined;
  embyAggregateWindowSecs: number;
  tmdbApiKey: string;
  clearTmdbApiKey: boolean;
  enableInlineButtons: boolean;
  disableNotification: boolean;
  protectContent: boolean;
  categoryRoutes: NonNullable<TelegramConfig['category_routes']>;
  onPatch: (patch: Partial<TelegramConfig>) => void;
  onUpdateRoute: (
    cat: TelegramTemplateEventKey,
    patch: { chat_id?: string; message_thread_id?: number | null }
  ) => void;
}

export const TelegramAdvancedRoutingSection = memo(function TelegramAdvancedRoutingSection({
  apiBaseUrl,
  apiBaseUrlError,
  messageThreadId,
  embyAggregateWindowSecs,
  tmdbApiKey,
  clearTmdbApiKey,
  enableInlineButtons,
  disableNotification,
  protectContent,
  categoryRoutes,
  onPatch,
  onUpdateRoute,
}: TelegramAdvancedRoutingSectionProps) {
  const advancedPanelId = useId();
  const [showAdvanced, setShowAdvanced] = useState(
    () =>
      Boolean(apiBaseUrlError) ||
      hasConfiguredAdvancedRouting({
        apiBaseUrl,
        messageThreadId,
        disableNotification,
        protectContent,
        categoryRoutes,
      })
  );

  useEffect(() => {
    if (apiBaseUrlError) {
      setShowAdvanced(true);
    }
  }, [apiBaseUrlError]);

  return (
    <Panel decorative>
      <DisclosureButton
        expanded={showAdvanced}
        controlsId={advancedPanelId}
        onClick={() => setShowAdvanced((prev) => !prev)}
        className="flex w-full items-center justify-between text-left"
      >
        <div>
          <div className="text-sm font-semibold text-ink-primary">高级发送、防抖聚合与话题路由</div>
          <div className="text-xs text-ink-muted mt-0.5">
            自建 API 代理、超级群 Topic 线程分流、静默推送、内容保护与 Emby 同季连发合并
          </div>
        </div>
        <DisclosureChevron expanded={showAdvanced} className="text-ink-muted" />
      </DisclosureButton>

      <CollapsiblePanel open={showAdvanced} id={advancedPanelId}>
        <div className="mt-4 pt-4 border-t border-border-subtle max-w-2xl space-y-1">
          <TelegramAdvancedDeliveryFields
            apiBaseUrl={apiBaseUrl}
            apiBaseUrlError={apiBaseUrlError}
            messageThreadId={messageThreadId}
            embyAggregateWindowSecs={embyAggregateWindowSecs}
            tmdbApiKey={tmdbApiKey}
            clearTmdbApiKey={clearTmdbApiKey}
            enableInlineButtons={enableInlineButtons}
            disableNotification={disableNotification}
            protectContent={protectContent}
            onPatch={onPatch}
          />
          <TelegramCategoryRoutesEditor
            categoryRoutes={categoryRoutes}
            onUpdateRoute={onUpdateRoute}
          />
        </div>
      </CollapsiblePanel>
    </Panel>
  );
});
