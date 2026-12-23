import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import {
  ExpandableQuote,
  InteractiveDetails,
  renderPreCode,
  sanitizePreviewHref,
  SpoilerSpan,
} from './previewBlocks';

describe('previewBlocks', () => {
  it('sanitizes preview href protocols and falls back to # for unsafe URLs', () => {
    expect(sanitizePreviewHref('  https://example.com/item  ')).toBe('https://example.com/item');
    expect(sanitizePreviewHref('http://example.com')).toBe('http://example.com');
    expect(sanitizePreviewHref('tg://resolve?domain=strmflow')).toBe(
      'tg://resolve?domain=strmflow'
    );
    expect(sanitizePreviewHref('mailto:test@example.com')).toBe('mailto:test@example.com');
    expect(sanitizePreviewHref('javascript:alert(1)')).toBe('#');
    expect(sanitizePreviewHref('data:text/html,hi')).toBe('#');
    expect(sanitizePreviewHref('')).toBe('#');
  });

  it('toggles SpoilerSpan via click and keyboard in light and dark themes', async () => {
    const user = userEvent.setup();
    const { rerender } = render(<SpoilerSpan isDark={false}>隐藏剧透</SpoilerSpan>);

    const spoiler = screen.getByRole('button', { name: '隐藏剧透' });
    expect(spoiler).toHaveAttribute('title', '点击查看剧透');
    expect(spoiler).toHaveClass('text-transparent');

    await user.click(spoiler);
    expect(spoiler).toHaveAttribute('title', '点击隐藏剧透');
    expect(spoiler).toHaveClass('text-slate-900');

    fireEvent.keyDown(spoiler, { key: 'Enter' });
    expect(spoiler).toHaveAttribute('title', '点击查看剧透');

    fireEvent.keyDown(spoiler, { key: ' ' });
    expect(spoiler).toHaveAttribute('title', '点击隐藏剧透');

    fireEvent.keyDown(spoiler, { key: 'Escape' });
    expect(spoiler).toHaveAttribute('title', '点击隐藏剧透');

    rerender(<SpoilerSpan isDark>隐藏剧透</SpoilerSpan>);
    expect(screen.getByRole('button', { name: '隐藏剧透' })).toHaveClass('text-slate-100');
  });

  it('renders ExpandableQuote for expandable and static quotes in light and dark themes', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <ExpandableQuote expandable isDark={false}>
        引用内容
      </ExpandableQuote>
    );

    const toggle = screen.getByRole('button', { name: '展开全部' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');

    await user.click(toggle);
    expect(screen.getByRole('button', { name: '收起引用' })).toHaveAttribute(
      'aria-expanded',
      'true'
    );

    rerender(
      <ExpandableQuote expandable={false} isDark>
        静态引用
      </ExpandableQuote>
    );
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    expect(screen.getByText('静态引用')).toBeInTheDocument();
  });

  it('toggles InteractiveDetails open and closed in light and dark themes', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <InteractiveDetails summary="详情标题" defaultOpen={false} isDark={false}>
        详情正文
      </InteractiveDetails>
    );

    const btn = screen.getByRole('button', { name: '详情标题' });
    expect(btn).toHaveAttribute('aria-expanded', 'false');
    expect(btn).not.toHaveAttribute('aria-controls');

    await user.click(btn);
    expect(btn).toHaveAttribute('aria-expanded', 'true');
    expect(btn).toHaveAttribute('aria-controls');
    expect(screen.getByText('详情正文')).toBeInTheDocument();

    rerender(
      <InteractiveDetails summary="暗色标题" defaultOpen isDark>
        暗色正文
      </InteractiveDetails>
    );
    expect(screen.getByRole('button', { name: '暗色标题' })).toHaveAttribute(
      'aria-expanded',
      'true'
    );
  });

  it('renders preformatted code and diff blocks with empty line preservation in light and dark themes', () => {
    const diffText = '\n+added line\n-removed line\ncontext\n\n';
    const { rerender } = render(<div>{renderPreCode('diff', diffText, 'k1', false)}</div>);

    expect(screen.getByText('diff')).toBeInTheDocument();
    expect(screen.getByText('+added line')).toHaveClass('text-emerald-700');
    expect(screen.getByText('-removed line')).toHaveClass('text-rose-700');
    expect(screen.getByText('context')).toHaveClass('text-slate-600');

    rerender(<div>{renderPreCode('diff', diffText, 'k2', true)}</div>);
    expect(screen.getByText('+added line')).toHaveClass('text-emerald-400');
    expect(screen.getByText('-removed line')).toHaveClass('text-rose-400');
    expect(screen.getByText('context')).toHaveClass('text-slate-300');

    rerender(<div>{renderPreCode('', 'plain line', 'k3', false)}</div>);
    expect(screen.getByText('plain line')).toHaveClass('text-slate-600');
  });
});
