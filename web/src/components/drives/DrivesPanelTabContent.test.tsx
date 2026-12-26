import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { DrivesPanelTabContent } from './DrivesPanelTabContent';
import type { DriveTreeController } from './useDriveTree';

function makeController(overrides: Partial<DriveTreeController> = {}): DriveTreeController {
  return {
    subTab: 'list',
    drives: [makeDrive()],
    accounts: [makeAccount()],
    pools: [],
    accountDriveRoles: [],
    activeJobs: [],
    jobsFetchedAt: Date.now(),
    pendingJobs: {},
    setPendingJobs: vi.fn(),
    driveActiveJobs: [],
    driveJobById: new Map(),
    controlDriveJob: vi.fn(async () => {}),
    onRefreshAll: vi.fn(async () => {}),
    triggerJobPoll: vi.fn(),
    scheduleJobPoll: vi.fn(),
    onCreateTaskFromFolders: vi.fn(),
    notify: vi.fn(),
    browserDriveId: 'drv-1',
    currentPath: '/',
    breadcrumbs: [{ id: '', name: 'Media Team Drive' }],
    treeItems: [],
    loadingTree: false,
    selectedMap: {},
    setSelectedMap: vi.fn(),
    browseDrive: vi.fn(),
    toggleSelectFolder: vi.fn(),
    selectedList: [],
    dupDriveId: 'drv-1',
    dupSummary: null,
    dupFilter: 'all',
    setDupFilter: vi.fn(),
    loadingDup: false,
    setShowDedupeModal: vi.fn(),
    setDedupeReport: vi.fn(),
    loadDuplicates: vi.fn(async () => {}),
    duplicates: [],
    filteredDuplicates: [],
    openEditDriveModal: vi.fn(),
    ...overrides,
  } as unknown as DriveTreeController;
}

describe('DrivesPanelTabContent', () => {
  it('renders list, tree, and duplicates tab panels with matching ARIA ids', async () => {
    const { rerender } = render(
      <ConfirmProvider>
        <DrivesPanelTabContent ctrl={makeController({ subTab: 'list' })} tabsPrefix="drv-tabs" />
      </ConfirmProvider>
    );

    const listPanel = screen.getByRole('tabpanel');
    expect(listPanel).toHaveAttribute('id', 'drv-tabs-panel-list');
    expect(listPanel).toHaveAttribute('aria-labelledby', 'drv-tabs-tab-list');
    expect(screen.getByText('Media Team Drive')).toBeInTheDocument();

    rerender(
      <ConfirmProvider>
        <DrivesPanelTabContent ctrl={makeController({ subTab: 'tree' })} tabsPrefix="drv-tabs" />
      </ConfirmProvider>
    );

    expect(await screen.findByText('网盘目录树')).toBeInTheDocument();
    expect(screen.getByRole('tabpanel')).toHaveAttribute('id', 'drv-tabs-panel-tree');

    rerender(
      <ConfirmProvider>
        <DrivesPanelTabContent
          ctrl={makeController({ subTab: 'duplicates' })}
          tabsPrefix="drv-tabs"
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText('同目录重名项')).toBeInTheDocument();
    expect(screen.getByRole('tabpanel')).toHaveAttribute('id', 'drv-tabs-panel-duplicates');
  });
});
