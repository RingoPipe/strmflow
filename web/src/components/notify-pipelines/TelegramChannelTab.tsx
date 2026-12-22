import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../types';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import type { TelegramPosterStyle } from './TelegramRichPreview';
import { TelegramAdvancedRoutingSection } from './telegram-channel/TelegramAdvancedRoutingSection';
import { TelegramBasicSettingsSection } from './telegram-channel/TelegramBasicSettingsSection';
import { TelegramTemplateWorkbenchSection } from './telegram-channel/TelegramTemplateWorkbenchSection';
import { useTelegramTemplateActions } from './telegram-channel/useTelegramTemplateActions';
import { normalizeTelegramParseMode } from './telegram-templates/templateEngine';
import type { NotifyToastFn, TelegramConfig } from './types';

const telegramTemplateStudioModalLoader = createRetryableLazy(() =>
  import('./TelegramTemplateStudioModal').then((m) => ({ default: m.TelegramTemplateStudioModal }))
);

const EMPTY_STRING_RECORD: Record<string, string> = {};
const EMPTY_BUTTONS_RECORD: Record<string, TelegramInlineButtonTemplate[][]> = {};
const EMPTY_SAVED_TEMPLATES: TelegramSavedTemplate[] = [];
const EMPTY_CATEGORY_ROUTES: NonNullable<TelegramConfig['category_routes']> = {};

export function TelegramChannelTab({
  value,
  fieldErrors,
  onChange,
  notify,
}: {
  value: TelegramConfig;
  fieldErrors?: Partial<Record<'chat_id', string>>;
  onChange: (next: TelegramConfig) => void;
  notify?: NotifyToastFn;
}) {
  const actions = useTelegramTemplateActions({ value, onChange, notify });
  const preset = value.template_preset || 'compact';
  const parseMode = normalizeTelegramParseMode(value.parse_mode);
  const posterStyle: TelegramPosterStyle =
    value.emby_poster_style === 'poster' ? 'poster' : 'backdrop';
  const enableInlineButtons = value.enable_inline_buttons !== false;

  return (
    <div className="space-y-4">
      <TelegramBasicSettingsSection
        enabled={value.enabled}
        botToken={value.bot_token}
        chatId={value.chat_id}
        chatIdError={fieldErrors?.chat_id}
        userWhitelist={value.user_whitelist}
        useGoogleProxy={value.use_google_proxy}
        notifyRealtimeStrm={value.notify_realtime_strm}
        notifySyncTask={value.notify_sync_task}
        notifyCircuitBreaker={value.notify_circuit_breaker}
        notifyEmbyEvent={value.notify_emby_event}
        filterWords={value.filter_words}
        onPatch={actions.patchConfig}
      />

      <TelegramTemplateWorkbenchSection
        activeEvent={actions.activeEvent}
        parseMode={parseMode}
        preset={preset}
        enableInlineButtons={enableInlineButtons}
        posterStyle={posterStyle}
        customTemplates={value.custom_templates ?? EMPTY_STRING_RECORD}
        customRichTemplates={value.custom_rich_templates ?? EMPTY_STRING_RECORD}
        customInlineButtons={value.custom_inline_buttons ?? EMPTY_BUTTONS_RECORD}
        savedTemplates={value.saved_templates ?? EMPTY_SAVED_TEMPLATES}
        activeTemplateIds={value.active_template_ids ?? EMPTY_STRING_RECORD}
        onSelectEvent={actions.setActiveEvent}
        onParseModeChange={actions.handleParseModeChange}
        onPresetChange={actions.handlePresetChange}
        onPosterStyleChange={actions.handlePosterStyleChange}
        onOpenStudioForCurrent={actions.openStudioForCurrent}
        onOpenStudioForBlank={actions.openStudioForBlank}
        onOpenStudioForTemplate={actions.openStudioForTemplate}
        onApplySavedTemplate={actions.handleApplySavedTemplate}
        onDuplicateSavedTemplate={actions.handleDuplicateSavedTemplate}
        onDeleteSavedTemplate={actions.handleDeleteSavedTemplate}
        onResetEventTemplates={actions.handleResetEventTemplates}
        onCopyToken={actions.handleCopyToken}
      />

      <TelegramAdvancedRoutingSection
        apiBaseUrl={value.api_base_url ?? ''}
        messageThreadId={value.message_thread_id}
        embyAggregateWindowSecs={value.emby_aggregate_window_secs ?? 5}
        tmdbApiKey={value.tmdb_api_key ?? ''}
        clearTmdbApiKey={Boolean(value.clear_tmdb_api_key)}
        enableInlineButtons={enableInlineButtons}
        disableNotification={Boolean(value.disable_notification)}
        protectContent={Boolean(value.protect_content)}
        categoryRoutes={value.category_routes ?? EMPTY_CATEGORY_ROUTES}
        onPatch={actions.patchConfig}
        onUpdateRoute={actions.updateRoute}
      />

      <LazyModalPresence open={actions.studioOpen}>
        {(isOpen) => (
          <LazyModalSlot
            loader={telegramTemplateStudioModalLoader}
            open={isOpen}
            label="通知模板工作台"
            contextDescription="当前 Telegram 通道配置已保留"
            onClose={actions.closeStudio}
            render={(StudioModal) => (
              <StudioModal
                open={isOpen}
                event={actions.activeEvent}
                initialTab={parseMode === 'rich' ? 'rich' : 'standard'}
                telegramConfig={value}
                editingTemplate={actions.editingTemplate}
                startBlank={actions.studioStartBlank}
                onPosterStyleChange={actions.handlePosterStyleChange}
                onApply={actions.handleApplyStudio}
                onSaveAsTemplate={actions.handleSaveAsTemplate}
                onClose={actions.closeStudio}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
