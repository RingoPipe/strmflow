import { describe, expect, it } from 'vitest';
import { resolveDropAction } from './fileManagerHelpers';

const noMod = { ctrlKey: false, altKey: false, metaKey: false, shiftKey: false };

describe('resolveDropAction', () => {
  it('defaults to move within the same writable store and switches to copy with Ctrl/Alt/Meta', () => {
    const drag = { srcMedium: 'local' as const, srcDriveId: '', srcReadOnly: false };

    expect(resolveDropAction(drag, 'local', '', noMod)).toEqual({
      action: 'move',
      sameStore: true,
    });
    expect(resolveDropAction(drag, 'local', '', { ...noMod, ctrlKey: true })).toEqual({
      action: 'copy',
      sameStore: true,
    });
    expect(resolveDropAction(drag, 'local', '', { ...noMod, altKey: true })).toEqual({
      action: 'copy',
      sameStore: true,
    });
    expect(resolveDropAction(drag, 'local', '', { ...noMod, metaKey: true })).toEqual({
      action: 'copy',
      sameStore: true,
    });
  });

  it('defaults to copy across different media or drives and switches to move with Shift', () => {
    const drag = { srcMedium: 'gdrive' as const, srcDriveId: 'drv-a', srcReadOnly: false };

    expect(resolveDropAction(drag, 'gdrive', 'drv-b', noMod)).toEqual({
      action: 'copy',
      sameStore: false,
    });
    expect(resolveDropAction(drag, 'gdrive', 'drv-b', { ...noMod, shiftKey: true })).toEqual({
      action: 'move',
      sameStore: false,
    });
    expect(resolveDropAction(drag, 'local', '', noMod)).toEqual({
      action: 'copy',
      sameStore: false,
    });
    expect(resolveDropAction(drag, 'local', '', { ...noMod, shiftKey: true })).toEqual({
      action: 'move',
      sameStore: false,
    });
  });

  it('always forces copy when the source is read-only regardless of modifiers or sameStore', () => {
    const drag = { srcMedium: 'gdrive' as const, srcDriveId: 'drv-a', srcReadOnly: true };

    expect(resolveDropAction(drag, 'gdrive', 'drv-a', noMod)).toEqual({
      action: 'copy',
      sameStore: true,
    });
    expect(resolveDropAction(drag, 'local', '', { ...noMod, shiftKey: true })).toEqual({
      action: 'copy',
      sameStore: false,
    });
  });
});
