import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { AppShellModals } from './AppShellModals';

vi.mock('../components/shell/CommandPalette', () => ({
  CommandPalette: ({ open, activeTab }: { open: boolean; activeTab: string }) =>
    open ? <div data-testid="mock-command-palette">palette:{activeTab}</div> : null,
}));

vi.mock('../components/shell/DeleteApprovalsModal', () => ({
  DeleteApprovalsModal: ({ open }: { open: boolean }) =>
    open ? <div data-testid="mock-approvals-modal">approvals</div> : null,
}));

describe('AppShellModals', () => {
  it('mounts both lazy modal slots when opened', async () => {
    render(
      <AppShellModals
        showApprovalsModal
        onCloseApprovalsModal={vi.fn()}
        commandPaletteOpen
        onCommandPaletteOpenChange={vi.fn()}
        onCloseCommandPalette={vi.fn()}
        activeTab="dashboard"
        theme="fog-light"
        themeMode="system"
        approvalCount={2}
        onNavigate={vi.fn()}
        onSelectTheme={vi.fn()}
        onSelectSystemTheme={vi.fn()}
        onOpenApprovalsModal={vi.fn()}
        commandPaletteBtnRef={createRef<HTMLButtonElement>()}
      />
    );

    expect(await screen.findByTestId('mock-approvals-modal')).toHaveTextContent('approvals');
    expect(await screen.findByTestId('mock-command-palette')).toHaveTextContent(
      'palette:dashboard'
    );
  });
});
