import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import type { StorageTabKey } from './storageHelpers';
import type { StoragePanelController } from './storagePanelTabs';
import { StoragePanelTabContent } from './StoragePanelTabContent';

function makeController(tab: StorageTabKey): StoragePanelController {
  return {
    tab,
    setTab: vi.fn(),
    editRc: null,
    setEditRc: vi.fn(),
    editRcDirty: false,
    savingRc: false,
    testingRclone: false,
    testingRcloneId: null,
    rcFieldErrors: {},
    saveRcloneItem: vi.fn(async () => true),
    openAddRclone: vi.fn(),
    openEditRclone: vi.fn(),
    closeRcloneModal: vi.fn(),
    toggleRclone: vi.fn(async () => {}),
    testRclone: vi.fn(async () => {}),
    deleteRclone: vi.fn(async () => {}),
    refreshingRclone: false,
    refreshAllRclone: vi.fn(async () => {}),
    editAl: null,
    setEditAl: vi.fn(),
    editAlDirty: false,
    savingAl: false,
    testingAlist: false,
    testingAlistId: null,
    alFieldErrors: {},
    saveAlistItem: vi.fn(async () => true),
    openAddAlist: vi.fn(),
    openEditAlist: vi.fn(),
    closeAlistModal: vi.fn(),
    toggleAlist: vi.fn(async () => {}),
    testAlist: vi.fn(async () => {}),
    deleteAlist: vi.fn(async () => {}),
    editMount: null,
    setEditMount: vi.fn(),
    editMountDirty: false,
    savingMount: false,
    testingMountId: null,
    mountFieldErrors: {},
    saveMountItem: vi.fn(async () => true),
    openAddMount: vi.fn(),
    openEditMount: vi.fn(),
    toggleMount: vi.fn(async () => {}),
    testMount: vi.fn(async () => {}),
    deleteMount: vi.fn(async () => {}),
    sharedRegex: [],
    setSharedRegex: vi.fn(),
    isDirty: false,
    reset: vi.fn(),
    saving: false,
    saveSharedRegex: vi.fn(async () => {}),
  };
}

describe('StoragePanelTabContent', () => {
  it('renders each storage tab view with matching tabpanel ARIA attributes', () => {
    const config = makeConfig();
    const cases: Array<{ tab: StorageTabKey; heading: string }> = [
      { tab: 'rclone', heading: 'Rclone RC 实例' },
      { tab: 'shared_regex', heading: '全局 Rclone 正则路径映射' },
      { tab: 'alist', heading: 'Alist 缓存实例' },
      { tab: 'mount', heading: '掉盘检测规则' },
    ];

    const { rerender } = render(
      <StoragePanelTabContent
        config={config}
        ctrl={makeController('rclone')}
        tabsPrefix="storage"
      />
    );

    for (const { tab, heading } of cases) {
      rerender(
        <StoragePanelTabContent config={config} ctrl={makeController(tab)} tabsPrefix="storage" />
      );
      const panel = screen.getByRole('tabpanel');
      expect(panel).toHaveAttribute('id', `storage-panel-${tab}`);
      expect(panel).toHaveAttribute('aria-labelledby', `storage-tab-${tab}`);
      expect(screen.getByText(heading)).toBeInTheDocument();
    }
  });
});
