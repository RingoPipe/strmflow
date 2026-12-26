import { FieldInput } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import {
  TELEGRAM_TEMPLATE_EVENTS,
  type TelegramTemplateEventKey,
} from '../../telegram-templates/templateEngine';
import type { TelegramConfig } from '../../types';
import { parseOptionalThreadId } from './advancedRoutingHelpers';

export interface TelegramCategoryRoutesEditorProps {
  categoryRoutes: NonNullable<TelegramConfig['category_routes']>;
  onUpdateRoute: (
    cat: TelegramTemplateEventKey,
    patch: { chat_id?: string; message_thread_id?: number | null }
  ) => void;
}

export function TelegramCategoryRoutesEditor({
  categoryRoutes,
  onUpdateRoute,
}: TelegramCategoryRoutesEditorProps) {
  return (
    <div className="pt-3 space-y-2">
      <div className="text-xs font-medium text-ink-secondary">
        按事件分类分流（可选，留空继承上方默认 Chat ID 与线程 ID）
      </div>
      <div className="space-y-2">
        {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
          const route = categoryRoutes[ev.key];
          return (
            <div
              key={ev.key}
              className="grid grid-cols-1 sm:grid-cols-[120px_1fr_140px] items-center gap-2"
            >
              <span className="text-xs text-ink-muted">{ev.label}</span>
              <FieldInput
                aria-label={`${ev.label} 专属 Chat ID`}
                value={route?.chat_id ?? ''}
                onChange={(e) => onUpdateRoute(ev.key, { chat_id: e.target.value })}
                placeholder="覆盖 Chat ID（留空继承）"
                className={`${inputCls} font-mono text-xs`}
              />
              <FieldInput
                aria-label={`${ev.label} 专属 Topic ID`}
                type="number"
                value={route?.message_thread_id ?? ''}
                onChange={(e) =>
                  onUpdateRoute(ev.key, {
                    message_thread_id: parseOptionalThreadId(e.target.value),
                  })
                }
                placeholder="Topic ID"
                className={`${inputCls} font-mono text-xs tabular-nums`}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}
