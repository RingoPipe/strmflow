import { describe, expect, it } from 'vitest';
import { makeFmEntry } from '../../../test/fixtures';
import type { PaneLocation } from '../fileManagerTypes';
import {
  buildPeerTransferTarget,
  focusFirstEnabledMenuItem,
  getContextMenuAnchorStyle,
  getContextMenuAriaLabel,
  isContextMenuTriggerTarget,
  resolveDownloadTargets,
} from './contextMenuHelpers';

describe('contextMenuHelpers', () => {
  it('computes fixed anchor style and ARIA labels', () => {
    expect(getContextMenuAnchorStyle(42, 84)).toEqual({
      position: 'fixed',
      left: 42,
      top: 84,
      width: 1,
      height: 1,
      pointerEvents: 'none',
    });
    expect(getContextMenuAriaLabel('item')).toBe('文件操作菜单');
    expect(getContextMenuAriaLabel('blank')).toBe('目录操作菜单');
  });

  it('resolves direct download eligibility and fallback targetEntry', () => {
    const fileA = makeFmEntry({ id: 'f1', name: 'a.mkv', is_dir: false });
    const fileB = makeFmEntry({ id: 'f2', name: 'b.mkv', is_dir: false });
    const dirA = makeFmEntry({ id: 'd1', name: 'dir', is_dir: true });

    expect(resolveDownloadTargets([], fileA)).toEqual({ targets: [fileA], canDirect: true });
    expect(resolveDownloadTargets([fileA, fileB], fileA)).toEqual({
      targets: [fileA, fileB],
      canDirect: true,
    });
    expect(resolveDownloadTargets([fileA, dirA], fileA)).toEqual({
      targets: [fileA, dirA],
      canDirect: false,
    });
    const sixFiles = Array.from({ length: 6 }, (_, i) =>
      makeFmEntry({ id: `f-${i}`, name: `f-${i}.mkv`, is_dir: false })
    );
    expect(resolveDownloadTargets(sixFiles, fileA).canDirect).toBe(false);
  });

  it('builds peer transfer payload from PaneLocation', () => {
    const peer: PaneLocation = {
      mediumId: 'gdrive:drv-1',
      medium: 'gdrive',
      driveId: 'drv-1',
      path: '/Movies',
      folderId: 'fld-1',
      readOnly: false,
    };
    expect(buildPeerTransferTarget(peer)).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '/Movies',
      folder_id: 'fld-1',
    });
  });

  it('focuses first enabled menuitem or falls back to container and detects trigger targets', () => {
    const container = document.createElement('div');
    container.tabIndex = -1;
    const disabledItem = document.createElement('div');
    disabledItem.setAttribute('role', 'menuitem');
    disabledItem.setAttribute('data-disabled', '');
    disabledItem.tabIndex = -1;
    const enabledItem = document.createElement('div');
    enabledItem.setAttribute('role', 'menuitem');
    enabledItem.tabIndex = 0;
    container.append(disabledItem, enabledItem);
    document.body.append(container);

    focusFirstEnabledMenuItem(null, true);
    focusFirstEnabledMenuItem(container, true);
    expect(document.activeElement).toBe(enabledItem);

    enabledItem.remove();
    focusFirstEnabledMenuItem(container, true);
    expect(document.activeElement).toBe(container);

    const trigger = document.createElement('button');
    trigger.setAttribute('data-ctx-menu-trigger', 'true');
    const icon = document.createElement('span');
    trigger.append(icon);
    expect(isContextMenuTriggerTarget(icon)).toBe(true);
    expect(isContextMenuTriggerTarget(container)).toBe(false);
    expect(isContextMenuTriggerTarget(null)).toBe(false);

    container.remove();
  });
});
