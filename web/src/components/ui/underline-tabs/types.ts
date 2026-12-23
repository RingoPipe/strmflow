import type React from 'react';

export interface UnderlineTabItem<T extends string> {
  key: T;
  label: string;
  count?: number | string;
  hasError?: boolean;
  errorLabel?: string;
  panelId?: string;
}

export interface IndicatorGeometry {
  left: number;
  width: number;
  ready: boolean;
}

export interface UnderlineTabsProps<T extends string> {
  tabs: UnderlineTabItem<T>[];
  active: T;
  onChange: (k: T) => void;
  right?: React.ReactNode;
  ariaLabel: string;
  idPrefix?: string;
}

export interface TabPanelProps {
  id: string;
  labelledBy?: string;
  hidden?: boolean;
  className?: string;
  children?: React.ReactNode;
}

export const DEFAULT_TAB_ERROR_LABEL = '存在错误';

export function resolveTabId(prefix: string, key: string): string {
  return `${prefix}-tab-${key}`;
}

export function resolvePanelId<T extends string>(prefix: string, tab: UnderlineTabItem<T>): string {
  return tab.panelId ?? `${prefix}-panel-${tab.key}`;
}

export function resolveTabErrorLabel(errorLabel?: string): string {
  return errorLabel?.trim() || DEFAULT_TAB_ERROR_LABEL;
}
