import type React from 'react';
import type { ConfirmOptions } from '../confirmContext';

export interface ModalFooterActions {
  requestClose: () => void;
}

export type ModalHeadingLevel = 'h2' | 'h3' | 'h4';

export interface ModalProps {
  open: boolean;
  title: string;
  headingLevel?: ModalHeadingLevel;
  subtitle?: React.ReactNode;
  headerIcon?: React.ReactNode;
  widthCls?: string;
  heightCls?: string;
  radiusCls?: string;
  contentClassName?: string;
  bodyClassName?: string;
  footerClassName?: string;
  subheader?: React.ReactNode;
  error?: React.ReactNode;
  onClose: () => void;
  onEscapeKeyDown?: (event: KeyboardEvent) => void;
  closeLabel?: string;
  dirty?: boolean;
  busy?: boolean;
  dirtyConfirm?: Partial<ConfirmOptions>;
  footer?: React.ReactNode | ((actions: ModalFooterActions) => React.ReactNode);
  children: React.ReactNode;
}

export const DEFAULT_DIRTY_CONFIRM: Required<Omit<ConfirmOptions, 'headingLevel'>> = {
  title: '放弃未保存的修改？',
  message: '当前表单有未保存的修改，关闭后这些修改将会丢失。',
  confirmLabel: '放弃修改',
  cancelLabel: '继续编辑',
  danger: true,
};

export const DEFAULT_MODAL_BODY_CLASS_NAME =
  'flex-1 min-w-0 min-h-0 overflow-y-auto overflow-x-hidden [scrollbar-gutter:stable] overscroll-contain p-4 sm:p-5';

export const DEFAULT_MODAL_FOOTER_CLASS_NAME =
  'shrink-0 flex flex-wrap items-center justify-end gap-2 px-4 sm:px-5 py-3 border-t border-border-subtle bg-surface-subtle/75';
