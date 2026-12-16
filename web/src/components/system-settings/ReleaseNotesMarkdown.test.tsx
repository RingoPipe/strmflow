import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { ReleaseNotesMarkdown } from './ReleaseNotesMarkdown';

describe('ReleaseNotesMarkdown', () => {
  it('renders fenced code blocks with semantic terminal surface, keyboard focusability, valid group role, and passes axe audit', async () => {
    const markdown = [
      '## v0.3.4',
      '',
      '- 修复日志滚动区键盘焦点可见性',
      '',
      '```bash',
      'docker compose pull && docker compose up -d',
      '```',
    ].join('\n');

    const { container } = render(<ReleaseNotesMarkdown markdown={markdown} />);

    const outerRegion = screen.getByRole('region', { name: '版本更新说明' });
    expect(outerRegion).toHaveAttribute('tabindex', '0');

    const codeBlock = screen.getByRole('group', { name: '版本更新代码块' });
    expect(codeBlock.tagName).toBe('PRE');
    expect(codeBlock).toHaveAttribute('tabindex', '0');
    expect(codeBlock).toHaveAttribute('role', 'group');
    expect(codeBlock).toHaveAttribute('aria-label', '版本更新代码块');
    expect(codeBlock).toHaveClass(
      'focus-visible:outline-offset-[-2px]',
      'border',
      'border-border-subtle',
      'bg-surface-terminal',
      'text-ink-primary'
    );
    expect(codeBlock).toHaveTextContent('docker compose pull && docker compose up -d');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
