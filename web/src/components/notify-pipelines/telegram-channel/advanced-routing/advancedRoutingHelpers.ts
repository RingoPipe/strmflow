import type { TelegramConfig } from '../../types';

export interface AdvancedRoutingInitialStateInput {
  apiBaseUrl: string;
  messageThreadId: number | null | undefined;
  disableNotification: boolean;
  protectContent: boolean;
  categoryRoutes: NonNullable<TelegramConfig['category_routes']>;
}

export function hasConfiguredAdvancedRouting({
  apiBaseUrl,
  messageThreadId,
  disableNotification,
  protectContent,
  categoryRoutes,
}: AdvancedRoutingInitialStateInput): boolean {
  return Boolean(
    apiBaseUrl.trim() ||
    messageThreadId ||
    disableNotification ||
    protectContent ||
    Object.keys(categoryRoutes).length > 0
  );
}

export function parseOptionalThreadId(raw: string): number | null {
  return raw.trim() ? Number(raw) : null;
}

export function clampEmbyAggregateWindowSecs(raw: string): number {
  return Math.max(0, Math.min(30, Number(raw) || 0));
}
