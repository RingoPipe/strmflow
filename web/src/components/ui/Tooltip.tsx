import React, { createContext, useContext, useRef, useState } from 'react';
import * as RadixTooltip from '@radix-ui/react-tooltip';
import { HelpCircle } from 'lucide-react';

const HasTooltipProviderContext = createContext(false);

export function TooltipProvider({
  children,
  delayDuration = 150,
  skipDelayDuration = 300,
}: {
  children: React.ReactNode;
  delayDuration?: number;
  skipDelayDuration?: number;
}) {
  return (
    <HasTooltipProviderContext.Provider value={true}>
      <RadixTooltip.Provider delayDuration={delayDuration} skipDelayDuration={skipDelayDuration}>
        {children}
      </RadixTooltip.Provider>
    </HasTooltipProviderContext.Provider>
  );
}

export function Tooltip({ text, label }: { text: string; label?: string }) {
  const hasProvider = useContext(HasTooltipProviderContext);
  const [open, setOpen] = useState(false);
  const pinnedByClickRef = useRef(false);
  const wasPinnedAtPointerDownRef = useRef(false);
  const ariaLabel = label ? `${label}说明` : '查看说明';

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      pinnedByClickRef.current = false;
    }
    setOpen(nextOpen);
  };

  const content = (
    <RadixTooltip.Root open={open} onOpenChange={handleOpenChange}>
      <span className="relative inline-flex items-center align-middle ml-1">
        <RadixTooltip.Trigger asChild>
          <button
            type="button"
            aria-label={ariaLabel}
            onPointerDown={() => {
              wasPinnedAtPointerDownRef.current = pinnedByClickRef.current;
            }}
            onClick={(e) => {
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
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] -my-3.5 -mx-3 lg:min-h-6 lg:min-w-6 lg:-my-1 lg:-mx-1 rounded-full text-ink-muted hover:text-ink-primary cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors duration-150"
          >
            <HelpCircle className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </RadixTooltip.Trigger>
      </span>
      <RadixTooltip.Portal>
        <RadixTooltip.Content
          side="top"
          align="center"
          sideOffset={6}
          collisionPadding={8}
          onEscapeKeyDown={() => {
            pinnedByClickRef.current = false;
            setOpen(false);
          }}
          onPointerDownOutside={() => {
            pinnedByClickRef.current = false;
            setOpen(false);
          }}
          className="z-[110] w-64 max-w-[calc(100vw-2rem)] rounded-lg bg-slate-900/95 dark:bg-zinc-800/95 border border-slate-700/80 dark:border-zinc-700 px-2.5 py-1.5 text-[11px] font-normal text-slate-100 shadow-popover leading-relaxed data-[state=delayed-open]:animate-popover-in data-[state=instant-open]:animate-popover-in data-[state=closed]:animate-popover-out"
        >
          {text}
          <RadixTooltip.Arrow className="fill-slate-900/95 dark:fill-zinc-800/95" />
        </RadixTooltip.Content>
      </RadixTooltip.Portal>
    </RadixTooltip.Root>
  );

  if (hasProvider) {
    return content;
  }

  return <TooltipProvider>{content}</TooltipProvider>;
}
