import React, { useContext, useMemo, useRef, useState } from 'react';
import * as RadixTooltip from '@radix-ui/react-tooltip';
import { splitMiddlePath } from '../../utils/pathTruncate';
import { TooltipProvider } from './Tooltip';
import { HasTooltipProviderContext } from './tooltipContext';

export interface PathDisplayProps {
  value: string;
  prefix?: string;
  mono?: boolean;
  className?: string;
  stopPropagation?: boolean;
  pinOnClick?: boolean;
  ariaLabel?: string;
  side?: 'top' | 'bottom' | 'left' | 'right';
  children?: React.ReactNode;
}

export function PathDisplay({
  value,
  prefix = '',
  mono = true,
  className = '',
  stopPropagation = false,
  pinOnClick = true,
  ariaLabel,
  side = 'top',
  children,
}: PathDisplayProps) {
  const hasProvider = useContext(HasTooltipProviderContext);
  const [open, setOpen] = useState(false);
  const pinnedByClickRef = useRef(false);
  const wasPinnedAtPointerDownRef = useRef(false);
  const lastPointerTypeRef = useRef('');

  const { head, tail } = useMemo(() => splitMiddlePath(value), [value]);

  if (!value && !children) {
    return null;
  }

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      pinnedByClickRef.current = false;
    }
    setOpen(nextOpen);
  };

  const fontCls = mono ? 'font-mono' : '';
  const triggerLabel = ariaLabel ?? value;

  const content = (
    <RadixTooltip.Root open={open} onOpenChange={handleOpenChange}>
      <RadixTooltip.Trigger asChild>
        <button
          type="button"
          aria-label={triggerLabel}
          onTouchStart={() => {
            lastPointerTypeRef.current = 'touch';
          }}
          onPointerDown={(e) => {
            if (e.pointerType) {
              lastPointerTypeRef.current = e.pointerType;
            }
            if (stopPropagation) {
              e.stopPropagation();
            }
            wasPinnedAtPointerDownRef.current = pinnedByClickRef.current;
          }}
          onDoubleClick={(e) => {
            if (stopPropagation) {
              e.stopPropagation();
            }
          }}
          onClick={(e) => {
            if (stopPropagation) {
              e.stopPropagation();
            }
            if (!pinOnClick && e.detail !== 0 && lastPointerTypeRef.current !== 'touch') {
              return;
            }
            e.preventDefault();
            if (e.detail === 0) {
              const next = !open;
              pinnedByClickRef.current = next;
              setOpen(next);
              return;
            }
            if (wasPinnedAtPointerDownRef.current) {
              wasPinnedAtPointerDownRef.current = false;
              pinnedByClickRef.current = false;
              setOpen(false);
            } else {
              pinnedByClickRef.current = true;
              setOpen(true);
            }
          }}
          className={`inline-flex items-center max-w-full overflow-hidden text-left align-middle rounded-sm min-h-[44px] min-w-[44px] py-1 lg:min-h-0 lg:min-w-0 lg:py-0 ${fontCls} ${className}`.trim()}
        >
          {children ??
            (tail ? (
              <>
                <span className="sr-only">
                  {prefix}
                  {value}
                </span>
                <span
                  aria-hidden="true"
                  className="inline-flex min-w-0 max-w-full overflow-hidden items-baseline"
                >
                  {prefix ? <span className="shrink-0 whitespace-pre">{prefix}</span> : null}
                  <span
                    className="min-w-0 overflow-hidden text-ellipsis whitespace-pre"
                    data-path-head=""
                  >
                    {head}
                  </span>
                  <span
                    className="shrink-0 max-w-[65%] overflow-hidden text-ellipsis whitespace-pre"
                    data-path-tail=""
                  >
                    {tail}
                  </span>
                </span>
              </>
            ) : (
              <span className="inline-flex min-w-0 max-w-full overflow-hidden items-baseline">
                <span className="min-w-0 truncate">
                  {prefix}
                  {value}
                </span>
              </span>
            ))}
        </button>
      </RadixTooltip.Trigger>
      <RadixTooltip.Portal>
        <RadixTooltip.Content
          side={side}
          align="start"
          sideOffset={6}
          collisionPadding={12}
          onEscapeKeyDown={(e) => {
            e.preventDefault();
            e.stopPropagation();
            pinnedByClickRef.current = false;
            wasPinnedAtPointerDownRef.current = false;
            setOpen(false);
          }}
          onPointerDownOutside={() => {
            pinnedByClickRef.current = false;
            setOpen(false);
          }}
          className="z-[110] max-w-[min(36rem,calc(100vw-2rem))] rounded-lg bg-surface-tooltip/95 border border-border-tooltip px-3 py-2 font-mono text-xs font-normal text-ink-tooltip shadow-popover break-all leading-relaxed select-text data-[state=delayed-open]:animate-popover-in data-[state=instant-open]:animate-popover-in data-[state=closed]:animate-popover-out"
        >
          {value}
          <RadixTooltip.Arrow className="fill-surface-tooltip/95" />
        </RadixTooltip.Content>
      </RadixTooltip.Portal>
    </RadixTooltip.Root>
  );

  if (hasProvider) {
    return content;
  }

  return <TooltipProvider>{content}</TooltipProvider>;
}
