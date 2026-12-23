import type React from 'react';
import { memo } from 'react';
import { Menu } from 'lucide-react';
import { usePageSubTitle } from '../../../stores/pageTitleStore';
import { BrandLogo } from '../BrandLogo';

export interface HeaderBreadcrumbProps {
  activeNavGroup: string;
  activeNavLabel: string;
  mobileNavOpen: boolean;
  onOpenMobileNav: () => void;
  mobileMenuBtnRef: React.RefObject<HTMLButtonElement>;
}

export const HeaderBreadcrumb = memo(function HeaderBreadcrumb({
  activeNavGroup,
  activeNavLabel,
  mobileNavOpen,
  onOpenMobileNav,
  mobileMenuBtnRef,
}: HeaderBreadcrumbProps) {
  const subTitle = usePageSubTitle();

  return (
    <div className="flex items-center gap-1.5 sm:gap-2 min-w-0 flex-1">
      <button
        ref={mobileMenuBtnRef}
        type="button"
        aria-label="打开导航菜单"
        aria-expanded={mobileNavOpen}
        aria-controls="mobile-nav-drawer"
        onClick={onOpenMobileNav}
        className="lg:hidden inline-flex items-center justify-center h-10 w-10 sm:h-11 sm:w-11 -ml-1 rounded-xl text-ink-secondary hover:bg-black/[0.04] dark:hover:bg-white/[0.06] active:scale-95 transition-all duration-150 shrink-0"
      >
        <Menu className="h-5 w-5" aria-hidden="true" />
      </button>
      <div className="flex items-center gap-1.5 sm:gap-2 text-[13.5px] leading-snug min-w-0 flex-1">
        <BrandLogo className="lg:hidden h-6 w-6 sm:h-7 sm:w-7 shrink-0" />
        <span className="hidden lg:inline text-ink-muted shrink-0">{activeNavGroup}</span>
        <span aria-hidden="true" className="hidden lg:inline text-ink-subtle/60 shrink-0">
          /
        </span>
        <span
          aria-current="page"
          className="text-[14.5px] lg:text-[13.5px] font-semibold tracking-[-0.015em] text-ink-primary truncate min-w-0"
        >
          {activeNavLabel}
        </span>
        {subTitle && (
          <>
            <span aria-hidden="true" className="hidden sm:inline text-ink-subtle/60 shrink-0">
              /
            </span>
            <span className="hidden sm:inline text-xs lg:text-[13px] font-medium text-ink-secondary truncate">
              {subTitle}
            </span>
          </>
        )}
      </div>
    </div>
  );
});
