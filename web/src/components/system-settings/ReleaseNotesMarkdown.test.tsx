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

  it('renders inline code, bold text, and http/https links across headings, lists, and paragraphs while passing axe audit', async () => {
    const markdown = [
      '### Release **v0.3.5** (`dev`) with [Docs](https://docs.example.com/v0.3.5)',
      '',
      '- Bullet with `pnpm test` and **bold** plus [HTTP Mirror](http://mirror.example.com/pkg) suffix.',
      '',
      'Lead text **strong span** middle `inline_code` and [HTTPS Guide](https://example.com/guide) tail.',
    ].join('\n');

    const { container } = render(<ReleaseNotesMarkdown markdown={markdown} />);

    const heading = container.querySelector('div.font-semibold');
    expect(heading).not.toBeNull();
    expect(heading).toHaveTextContent('Release v0.3.5 (dev) with Docs');
    expect(heading?.querySelector('strong')).toHaveTextContent('v0.3.5');
    expect(heading?.querySelector('code')).toHaveTextContent('dev');

    const docsLink = screen.getByRole('link', { name: 'Docs' });
    expect(docsLink).toHaveAttribute('href', 'https://docs.example.com/v0.3.5');
    expect(docsLink).toHaveAttribute('target', '_blank');
    expect(docsLink).toHaveAttribute('rel', 'noreferrer');

    const bullet = container.querySelector('ul li');
    expect(bullet).not.toBeNull();
    expect(bullet).toHaveTextContent('Bullet with pnpm test and bold plus HTTP Mirror suffix.');
    expect(bullet?.querySelector('code')).toHaveTextContent('pnpm test');
    expect(bullet?.querySelector('strong')).toHaveTextContent('bold');

    const httpLink = screen.getByRole('link', { name: 'HTTP Mirror' });
    expect(httpLink).toHaveAttribute('href', 'http://mirror.example.com/pkg');
    expect(httpLink).toHaveAttribute('target', '_blank');
    expect(httpLink).toHaveAttribute('rel', 'noreferrer');

    const paragraph = container.querySelector('p');
    expect(paragraph).not.toBeNull();
    expect(paragraph).toHaveTextContent(
      'Lead text strong span middle inline_code and HTTPS Guide tail.'
    );
    expect(paragraph?.querySelector('strong')).toHaveTextContent('strong span');
    expect(paragraph?.querySelector('code')).toHaveTextContent('inline_code');

    const httpsLink = screen.getByRole('link', { name: 'HTTPS Guide' });
    expect(httpsLink).toHaveAttribute('href', 'https://example.com/guide');
    expect(httpsLink).toHaveAttribute('target', '_blank');
    expect(httpsLink).toHaveAttribute('rel', 'noreferrer');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('rejects javascript/data protocols and malformed inline links as plain text without anchor elements', () => {
    const markdown = [
      'Unsafe [JS](javascript:alert(1)) and [Data](data:text/html,<script>alert(1)</script>).',
      '',
      'Malformed [](https://example.com) [Plain] [Nested [tag]](https://example.com) [Space](https://example.com/a b) [BareHttp](http://) [BareHttps](https://) [Unclosed](https://example.com/path',
    ].join('\n');

    const { container } = render(<ReleaseNotesMarkdown markdown={markdown} />);

    expect(container.querySelectorAll('a')).toHaveLength(0);
    expect(
      screen.getByText(
        'Unsafe [JS](javascript:alert(1)) and [Data](data:text/html,<script>alert(1)</script>).'
      )
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        'Malformed [](https://example.com) [Plain] [Nested [tag]](https://example.com) [Space](https://example.com/a b) [BareHttp](http://) [BareHttps](https://) [Unclosed](https://example.com/path'
      )
    ).toBeInTheDocument();
  });
});
