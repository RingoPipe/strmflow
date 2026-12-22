import type { RefObject } from 'react';
import type { ModuleTabKey } from '../types/common';
import type { ThemeId, ThemeMode } from '../hooks/useTheme';
import { LazyModalPresence } from '../components/ui/LazyModalPresence';
import { LazyModalSlot } from '../components/ui/LazyModalSlot';
import { commandPaletteLoader, deleteApprovalsModalLoader } from './appLoaders';

interface AppShellModalsProps {
  showApprovalsModal: boolean;
  onCloseApprovalsModal: () => void;
  commandPaletteOpen: boolean;
  onCommandPaletteOpenChange: (open: boolean) => void;
  onCloseCommandPalette: () => void;
  activeTab: ModuleTabKey;
  theme: ThemeId;
  themeMode: ThemeMode;
  approvalCount: number;
  onNavigate: (nextTab: ModuleTabKey) => void;
  onSelectTheme: (theme: ThemeId) => void;
  onSelectSystemTheme: () => void;
  onOpenApprovalsModal: () => void;
  commandPaletteBtnRef: RefObject<HTMLButtonElement>;
}

export function AppShellModals({
  showApprovalsModal,
  onCloseApprovalsModal,
  commandPaletteOpen,
  onCommandPaletteOpenChange,
  onCloseCommandPalette,
  activeTab,
  theme,
  themeMode,
  approvalCount,
  onNavigate,
  onSelectTheme,
  onSelectSystemTheme,
  onOpenApprovalsModal,
  commandPaletteBtnRef,
}: AppShellModalsProps) {
  return (
    <>
      <LazyModalPresence open={showApprovalsModal}>
        {(open) => (
          <LazyModalSlot
            loader={deleteApprovalsModalLoader}
            open={open}
            label="待办审批"
            contextDescription="当前工作区状态已保留"
            onClose={onCloseApprovalsModal}
            render={(DeleteApprovalsModal) => (
              <DeleteApprovalsModal open={open} onClose={onCloseApprovalsModal} />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={commandPaletteOpen}>
        {(open) => (
          <LazyModalSlot
            loader={commandPaletteLoader}
            open={open}
            label="全局命令面板"
            contextDescription="当前工作区状态已保留"
            onClose={onCloseCommandPalette}
            render={(CommandPalette) => (
              <CommandPalette
                open={open}
                onOpenChange={onCommandPaletteOpenChange}
                activeTab={activeTab}
                theme={theme}
                themeMode={themeMode}
                approvalCount={approvalCount}
                onNavigate={onNavigate}
                onSelectTheme={onSelectTheme}
                onSelectSystemTheme={onSelectSystemTheme}
                onOpenApprovalsModal={onOpenApprovalsModal}
                returnFocusRef={commandPaletteBtnRef}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
