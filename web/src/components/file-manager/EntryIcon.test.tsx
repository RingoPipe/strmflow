import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { EntryIcon } from './EntryIcon';

describe('EntryIcon', () => {
  it('renders folder icon when isDir is true or kind is dir', () => {
    const { container: byFlag } = render(<EntryIcon kind="video" isDir={true} />);
    expect(byFlag.querySelector('svg')).toHaveClass('lucide-folder', 'text-amber-500');

    const { container: byKind } = render(<EntryIcon kind="dir" isDir={false} />);
    expect(byKind.querySelector('svg')).toHaveClass('lucide-folder', 'text-amber-500');
  });

  it('renders distinct icons for video, strm, subtitle, image, text, and unknown fallback kinds', () => {
    const cases: Array<{ kind: string; expectedClass: string }> = [
      { kind: 'video', expectedClass: 'lucide-film' },
      { kind: 'strm', expectedClass: 'lucide-file-code-2' },
      { kind: 'subtitle', expectedClass: 'lucide-subtitles' },
      { kind: 'image', expectedClass: 'lucide-image' },
      { kind: 'text', expectedClass: 'lucide-file-text' },
      { kind: 'other', expectedClass: 'lucide-file' },
      { kind: '', expectedClass: 'lucide-file' },
    ];

    for (const { kind, expectedClass } of cases) {
      const { container, unmount } = render(<EntryIcon kind={kind} isDir={false} />);
      const svg = container.querySelector('svg');
      expect(svg).not.toBeNull();
      expect(svg).toHaveClass(expectedClass);
      unmount();
    }
  });
});
