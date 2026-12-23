import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { makeMedium } from '../../../test/fixtures';
import { useFilePaneMedium } from './useFilePaneMedium';

describe('useFilePaneMedium', () => {
  it('selects initial medium when media loads asynchronously and falls back when selected medium disappears', () => {
    const localA = makeMedium({ id: 'local:/a', group: 'local', medium: 'local' });
    const mountB = makeMedium({ id: 'mount:/b', group: 'mount', medium: 'local' });
    const gdriveC = makeMedium({ id: 'gdrive:c', group: 'gdrive', medium: 'gdrive' });

    const { result, rerender } = renderHook(
      ({ media, initialMediumId }) => useFilePaneMedium(media, initialMediumId),
      {
        initialProps: { media: [] as ReturnType<typeof makeMedium>[], initialMediumId: '' },
      }
    );

    expect(result.current.activeMedium).toBeNull();
    expect(result.current.selectedMediumId).toBe('');

    rerender({ media: [localA, mountB, gdriveC], initialMediumId: '' });
    expect(result.current.selectedMediumId).toBe('local:/a');
    expect(result.current.activeMedium?.id).toBe('local:/a');
    expect(result.current.localMedia).toEqual([localA]);
    expect(result.current.mountMedia).toEqual([mountB]);
    expect(result.current.gdriveMedia).toEqual([gdriveC]);

    act(() => {
      result.current.setSelectedMediumId('mount:/b');
    });
    expect(result.current.activeMedium?.id).toBe('mount:/b');

    // Removing the currently selected medium falls back to media[0]
    rerender({ media: [localA, gdriveC], initialMediumId: '' });
    expect(result.current.selectedMediumId).toBe('local:/a');
    expect(result.current.activeMedium?.id).toBe('local:/a');
  });
});
