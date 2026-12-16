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

  it('parses links with balanced parentheses and rejects non-http schemes', () => {
    const markdown = [
      'See [Spec](https://example.com/wiki/Foo_(bar)) and [Nested](https://example.com/a_(b_(c))).',
      '',
      'Unsafe [Click](javascript:alert(1)) stays plain text.',
    ].join('\n');

    render(<ReleaseNotesMarkdown markdown={markdown} />);

    const specLink = screen.getByRole('link', { name: 'Spec' });
    expect(specLink).toHaveAttribute('href', 'https://example.com/wiki/Foo_(bar)');
    expect(specLink).toHaveAttribute('target', '_blank');
    expect(specLink).toHaveAttribute('rel', 'noreferrer');

    const nestedLink = screen.getByRole('link', { name: 'Nested' });
    expect(nestedLink).toHaveAttribute('href', 'https://example.com/a_(b_(c))');

    expect(screen.queryByRole('link', { name: 'Click' })).not.toBeInTheDocument();
    expect(screen.getByText(/Unsafe \[Click\]\(javascript:alert\(1\)\)/)).toBeInTheDocument();
  });

  it('renders numbered lines as an ordered list and separates them from paragraphs', () => {
    const markdown = ['Upgrade steps:', '1. **Backup** config', '2. Run `strmflow --version`'].join(
      '\n'
    );

    const { container } = render(<ReleaseNotesMarkdown markdown={markdown} />);

    expect(screen.getByText('Upgrade steps:').tagName).toBe('P');
    const ol = container.querySelector('ol');
    expect(ol).not.toBeNull();
    const items = ol?.querySelectorAll('li') ?? [];
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent('Backup config');
    expect(items[0].querySelector('strong')).toHaveTextContent('Backup');
    expect(items[1]).toHaveTextContent('Run strmflow --version');
    expect(items[1].querySelector('code')).toHaveTextContent('strmflow --version');
  });

  it('returns null for empty or whitespace-only markdown', () => {
    const { container: whitespaceContainer } = render(
      <ReleaseNotesMarkdown markdown={'   \n  '} />
    );
    expect(whitespaceContainer).toBeEmptyDOMElement();

    const { container: emptyContainer } = render(<ReleaseNotesMarkdown markdown="" />);
    expect(emptyContainer).toBeEmptyDOMElement();
  });
});
