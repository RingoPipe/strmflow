import * as Dialog from '@radix-ui/react-dialog';
import { AlertBanner } from '../AlertBanner';
import { ModalHeader } from './ModalHeader';
import {
  DEFAULT_MODAL_BODY_CLASS_NAME,
  DEFAULT_MODAL_FOOTER_CLASS_NAME,
  type ModalProps,
} from './types';
import { useModalController } from './useModalController';

export function Modal({
  open,
  title,
  headingLevel = 'h2',
  subtitle,
  headerIcon,
  widthCls = 'max-w-3xl',
  heightCls = '',
  radiusCls = 'rounded-xl',
  contentClassName = '',
  bodyClassName = DEFAULT_MODAL_BODY_CLASS_NAME,
  footerClassName = DEFAULT_MODAL_FOOTER_CLASS_NAME,
  subheader,
  error,
  onClose,
  onEscapeKeyDown,
  closeLabel = '关闭弹窗',
  dirty = false,
  busy = false,
  dirtyConfirm,
  footer,
  children,
}: ModalProps) {
  const {
    contentRef,
    requestClose,
    handleOpenAutoFocus,
    handleCloseAutoFocus,
    handleEscapeKeyDown,
    handlePointerDownOutside,
  } = useModalController({
    open,
    title,
    dirty,
    busy,
    dirtyConfirm,
    onClose,
    onEscapeKeyDown,
  });

  const resolvedFooter = typeof footer === 'function' ? footer({ requestClose }) : footer;

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) requestClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-surface-scrim/45 dark:bg-surface-scrim/65 backdrop-blur-[4px] p-2 sm:p-4 pt-[max(0.5rem,env(safe-area-inset-top,0px))] pb-[max(0.5rem,env(safe-area-inset-bottom,0px))] data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            ref={contentRef}
            aria-modal="true"
            aria-busy={busy || undefined}
            {...(subtitle ? {} : { 'aria-describedby': undefined })}
            onOpenAutoFocus={handleOpenAutoFocus}
            onCloseAutoFocus={handleCloseAutoFocus}
            onEscapeKeyDown={handleEscapeKeyDown}
            onPointerDownOutside={handlePointerDownOutside}
            className={`w-full ${widthCls} ${heightCls} sf-modal-max-h sm:sf-max-h-90vh flex flex-col ${radiusCls} border border-border-default surface-elevated text-ink-primary shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out ${contentClassName}`.trim()}
          >
            <ModalHeader
              title={title}
              headingLevel={headingLevel}
              subtitle={subtitle}
              headerIcon={headerIcon}
              closeLabel={closeLabel}
              busy={busy}
              onRequestClose={requestClose}
            />
            {subheader && (
              <div className="shrink-0 px-4 sm:px-5 pt-2.5 bg-surface-elevated">{subheader}</div>
            )}
            <div className={bodyClassName}>
              {error && (
                <AlertBanner variant="danger" className="mb-3">
                  {error}
                </AlertBanner>
              )}
              {children}
            </div>
            {resolvedFooter && <div className={footerClassName}>{resolvedFooter}</div>}
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
