import React from 'react';
import { AlertCircle, AlertTriangle, Info } from 'lucide-react';

export type AlertBannerVariant = 'danger' | 'warning' | 'info';
export type AlertBannerLive = 'assertive' | 'polite' | 'off';

export interface AlertBannerProps {
  variant?: AlertBannerVariant;
  live?: AlertBannerLive;
  heading?: React.ReactNode;
  items?: React.ReactNode[];
  action?: React.ReactNode;
  compact?: boolean;
  className?: string;
  children?: React.ReactNode;
}

const VARIANT_CLASSES: Record<AlertBannerVariant, string> = {
  danger: 'border-border-danger bg-surface-danger text-ink-danger',
  warning: 'border-border-warning bg-surface-warning text-ink-warning',
  info: 'border-border-info bg-surface-info text-ink-info',
};

function BannerIcon({ variant }: { variant: AlertBannerVariant }) {
  if (variant === 'danger') {
    return <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" aria-hidden="true" />;
  }
  if (variant === 'warning') {
    return <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" aria-hidden="true" />;
  }
  return <Info className="h-3.5 w-3.5 shrink-0 mt-0.5" aria-hidden="true" />;
}

export function AlertBanner({
  variant = 'danger',
  live,
  heading,
  items,
  action,
  compact = false,
  className = '',
  children,
}: AlertBannerProps) {
  const resolvedLive: AlertBannerLive = live ?? (variant === 'danger' ? 'assertive' : 'polite');
  const role =
    resolvedLive === 'assertive' ? 'alert' : resolvedLive === 'polite' ? 'status' : undefined;
  const paddingCls = compact ? 'px-2.5 py-1.5 text-[11px] rounded-md' : 'p-3 text-xs rounded-lg';

  return (
    <div
      role={role}
      className={`border ${VARIANT_CLASSES[variant]} ${paddingCls} ${className}`.trim()}
    >
      <div className="flex items-start justify-between gap-2.5">
        <div className="flex items-start gap-2 min-w-0 flex-1">
          <BannerIcon variant={variant} />
          <div className="min-w-0 flex-1 space-y-1">
            {heading && <div className="font-semibold leading-snug">{heading}</div>}
            {children && <div className="leading-snug">{children}</div>}
            {items && items.length > 0 && (
              <ul className="list-disc pl-4 space-y-0.5 leading-snug">
                {items.map((item, idx) => (
                  <li key={idx}>{item}</li>
                ))}
              </ul>
            )}
          </div>
        </div>
        {action && <div className="shrink-0 flex items-center">{action}</div>}
      </div>
    </div>
  );
}
