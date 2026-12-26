import type React from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import type { ModalHeadingLevel } from './types';

interface ModalHeaderProps {
  title: string;
  headingLevel: ModalHeadingLevel;
  subtitle?: React.ReactNode;
  headerIcon?: React.ReactNode;
  closeLabel: string;
  busy: boolean;
  onRequestClose: () => void;
}

export function ModalHeader({
  title,
  headingLevel,
  subtitle,
  headerIcon,
  closeLabel,
  busy,
  onRequestClose,
}: ModalHeaderProps) {
  const HeadingTag = headingLevel;

  return (
    <div className="shrink-0 flex items-center justify-between gap-2 px-4 sm:px-5 py-3 sm:py-3.5 border-b border-border-subtle">
      {headerIcon || subtitle ? (
        <div className="flex items-center gap-3 min-w-0">
          {headerIcon}
          <div className="min-w-0">
            <Dialog.Title asChild>
              <HeadingTag className="text-sm font-semibold tracking-tight text-ink-primary min-w-0 truncate">
                {title}
              </HeadingTag>
            </Dialog.Title>
            {subtitle && (
              <Dialog.Description asChild>
                <div className="text-[11px] text-ink-muted truncate">{subtitle}</div>
              </Dialog.Description>
            )}
          </div>
        </div>
      ) : (
        <Dialog.Title asChild>
          <HeadingTag className="text-sm font-semibold tracking-tight text-ink-primary min-w-0 truncate">
            {title}
          </HeadingTag>
        </Dialog.Title>
      )}
      <button
        type="button"
        disabled={busy}
        aria-label={closeLabel}
        onClick={onRequestClose}
        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-black/[0.05] dark:hover:bg-white/[0.08] hover:text-ink-primary active:scale-95 disabled:opacity-40 disabled:pointer-events-none transition-all duration-150 shrink-0"
      >
        <X className="h-4 w-4" aria-hidden="true" />
      </button>
    </div>
  );
}
