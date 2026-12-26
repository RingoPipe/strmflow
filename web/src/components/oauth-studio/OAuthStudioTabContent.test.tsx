import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { makeAccount, makeConfig, makeDrive, makePool } from '../../test/fixtures';
import type { OAuthAppDraft } from '../../types/config';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { OAuthStudioTabContent } from './OAuthStudioTabContent';
import type { OAuthStudioSectionTab } from './types';
import { useAccountListState } from './useAccountListState';

vi.mock('../AccountPoolTab', () => ({
  AccountPoolTab: ({
    accounts,
    pools,
  }: {
    accounts: Array<{ id: string }>;
    pools: Array<{ id: string }>;
  }) => (
    <div data-testid="mock-account-pool-tab">
      pools:{pools.length}/accounts:{accounts.length}
    </div>
  ),
}));

vi.mock('../SaAutoProvisionTab', () => ({
  SaAutoProvisionTab: ({
    onOpenAddOAuth,
  }: {
    onOpenAddOAuth: (scopeMode?: OAuthAppDraft['scope_mode']) => void;
  }) => (
    <div data-testid="mock-auto-sa-tab">
      <button type="button" onClick={() => onOpenAddOAuth('sa_provision')}>
        trigger-add-oauth
      </button>
    </div>
  ),
}));

vi.mock('../accounts/modals/ServiceAccountImportTab', () => ({
  ServiceAccountImportTab: ({ onImported }: { onImported: () => Promise<void> }) => (
    <div data-testid="mock-import-sa-tab">
      <button
        type="button"
        onClick={() => {
          void onImported();
        }}
      >
        trigger-imported
      </button>
    </div>
  ),
}));

interface HarnessProps {
  sectionTab: OAuthStudioSectionTab;
  onSectionTabChange?: (tab: OAuthStudioSectionTab) => void;
  onOpenAddModal?: (scopeMode?: OAuthAppDraft['scope_mode']) => void;
}

function TabContentHarness({
  sectionTab,
  onSectionTabChange = vi.fn(),
  onOpenAddModal = vi.fn(),
}: HarnessProps) {
  const accounts = [makeAccount({ id: 'acc-1', name: 'Studio OAuth' })];
  const pools = [makePool({ id: 'pool-1', name: 'Main Pool', account_ids: ['acc-1'] })];
  const listState = useAccountListState(accounts, pools);

  return (
    <ConfirmProvider>
      <OAuthStudioTabContent
        sectionTab={sectionTab}
        tabsPrefix="oauth-tabs"
        config={makeConfig()}
        accounts={accounts}
        pools={pools}
        accountHealth={[]}
        accountDriveRoles={[]}
        drives={[makeDrive()]}
        activeJobs={[]}
        listState={listState}
        onSectionTabChange={onSectionTabChange}
        onOpenAddModal={onOpenAddModal}
        onEditAccount={vi.fn()}
        onOpenDirectCleanup={vi.fn()}
        onDiscoveredDrives={vi.fn()}
      />
    </ConfirmProvider>
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('OAuthStudioTabContent', () => {
  it('renders AccountsListTab with matching TabPanel ARIA attributes', () => {
    render(<TabContentHarness sectionTab="accounts" />);

    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveAttribute('id', 'oauth-tabs-panel-accounts');
    expect(panel).toHaveAttribute('aria-labelledby', 'oauth-tabs-tab-accounts');
    expect(screen.getByText('Studio OAuth')).toBeInTheDocument();
  });

  it('renders lazy AccountPoolTab for pools section', async () => {
    render(<TabContentHarness sectionTab="pools" />);

    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveAttribute('id', 'oauth-tabs-panel-pools');
    expect(await screen.findByTestId('mock-account-pool-tab')).toHaveTextContent(
      'pools:1/accounts:1'
    );
  });

  it('renders lazy SaAutoProvisionTab and forwards onOpenAddOAuth', async () => {
    const user = userEvent.setup();
    const onOpenAddModal = vi.fn();

    render(<TabContentHarness sectionTab="auto_sa" onOpenAddModal={onOpenAddModal} />);

    expect(await screen.findByTestId('mock-auto-sa-tab')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'trigger-add-oauth' }));
    expect(onOpenAddModal).toHaveBeenCalledWith('sa_provision');
  });

  it('renders lazy ServiceAccountImportTab and refreshes accounts then switches to pools on import', async () => {
    const user = userEvent.setup();
    const onSectionTabChange = vi.fn();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);

    render(<TabContentHarness sectionTab="import_sa" onSectionTabChange={onSectionTabChange} />);

    expect(await screen.findByTestId('mock-import-sa-tab')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'trigger-imported' }));

    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(onSectionTabChange).toHaveBeenCalledWith('pools');
  });

  it('does not switch tabs after unmount if refreshAccountsDomain resolves late', async () => {
    const user = userEvent.setup();
    const onSectionTabChange = vi.fn();
    let resolveRefresh!: () => void;
    const refreshPromise = new Promise<void>((resolve) => {
      resolveRefresh = resolve;
    });
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockReturnValueOnce(refreshPromise);

    const { unmount } = render(
      <TabContentHarness sectionTab="import_sa" onSectionTabChange={onSectionTabChange} />
    );

    expect(await screen.findByTestId('mock-import-sa-tab')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'trigger-imported' }));
    unmount();

    resolveRefresh();
    await refreshPromise;

    expect(onSectionTabChange).not.toHaveBeenCalled();
  });

  it('deduplicates concurrent onImported callbacks while refreshAccountsDomain is in flight', async () => {
    const user = userEvent.setup();
    const onSectionTabChange = vi.fn();
    let resolveRefresh!: () => void;
    const refreshPromise = new Promise<void>((resolve) => {
      resolveRefresh = resolve;
    });
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockReturnValueOnce(refreshPromise);

    render(<TabContentHarness sectionTab="import_sa" onSectionTabChange={onSectionTabChange} />);

    const triggerBtn = await screen.findByRole('button', { name: 'trigger-imported' });
    await user.click(triggerBtn);
    await user.click(triggerBtn);

    expect(refreshSpy).toHaveBeenCalledTimes(1);

    resolveRefresh();
    await refreshPromise;

    expect(onSectionTabChange).toHaveBeenCalledTimes(1);
    expect(onSectionTabChange).toHaveBeenCalledWith('pools');
  });
});
