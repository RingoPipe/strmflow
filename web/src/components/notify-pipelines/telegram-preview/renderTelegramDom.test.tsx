import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import {
  renderDomNode,
  renderTextWithNewlines,
  splitStandardParagraphs,
  type RenderCtx,
} from './renderTelegramDom';
import {
  extractPreCodeMeta,
  getHeadingSizeClass,
  getInlineButtonClass,
  resolvePreviewImageSrc,
} from './telegramDomHelpers';

function parseSingleElement(html: string): Element {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  return doc.body.firstElementChild as Element;
}

function renderHtml(html: string, ctx: RenderCtx, preserveNewlines = false) {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const nodes = Array.from(doc.body.childNodes).map((child, idx) =>
    renderDomNode(child, `node-${idx}`, ctx, preserveNewlines)
  );
  return render(<div>{nodes}</div>);
}

describe('telegramDomHelpers', () => {
  it('resolves inline button classes for all styles in light and dark themes', () => {
    expect(getInlineButtonClass('primary', true)).toContain('text-emerald-100');
    expect(getInlineButtonClass('primary', false)).toContain('bg-surface-success-solid');
    expect(getInlineButtonClass('success', false)).toContain('bg-surface-success-solid');
    expect(getInlineButtonClass('danger', false)).toContain('bg-surface-danger-solid');
    expect(getInlineButtonClass('destructive', true)).toContain('bg-surface-danger-solid');
    expect(getInlineButtonClass('default', true)).toContain('text-slate-100');
    expect(getInlineButtonClass('', false)).toContain('text-slate-700');
  });

  it('maps heading tags to size classes', () => {
    expect(getHeadingSizeClass('h1')).toBe('text-[16px]');
    expect(getHeadingSizeClass('h2')).toBe('text-[14.5px]');
    expect(getHeadingSizeClass('h3')).toBe('text-[13.5px]');
    expect(getHeadingSizeClass('h4')).toBe('text-[12.5px]');
  });

  it('resolves safe preview image sources and rejects unsafe or empty values', () => {
    expect(resolvePreviewImageSrc('tg://poster', 'https://cdn.example.com/p.jpg')).toBe(
      'https://cdn.example.com/p.jpg'
    );
    expect(resolvePreviewImageSrc('tg://poster', null)).toBeNull();
    expect(resolvePreviewImageSrc('https://cdn.example.com/cover.png', null)).toBe(
      'https://cdn.example.com/cover.png'
    );
    expect(resolvePreviewImageSrc('http://cdn.example.com/cover.png', null)).toBe(
      'http://cdn.example.com/cover.png'
    );
    expect(resolvePreviewImageSrc('/assets/cover.png', null)).toBe('/assets/cover.png');
    expect(resolvePreviewImageSrc('javascript:alert(1)', null)).toBeNull();
    expect(resolvePreviewImageSrc('#', null)).toBeNull();
    expect(resolvePreviewImageSrc('   ', null)).toBeNull();
  });

  it('extracts code language and text from pre elements with or without nested code', () => {
    const withCode = parseSingleElement('<pre><code class="language-ts">const x = 1;</code></pre>');
    expect(extractPreCodeMeta(withCode)).toEqual({ lang: 'ts', text: 'const x = 1;' });

    const barePre = parseSingleElement('<pre class="language-json">{"ok":true}</pre>');
    expect(extractPreCodeMeta(barePre)).toEqual({ lang: 'json', text: '{"ok":true}' });

    const plainPre = parseSingleElement('<pre>plain text</pre>');
    expect(extractPreCodeMeta(plainPre)).toEqual({ lang: '', text: 'plain text' });
  });

  it('splits standard paragraphs while preserving existing block markup', () => {
    expect(splitStandardParagraphs('   ')).toBe('');
    expect(splitStandardParagraphs('<p>already wrapped</p>')).toBe('<p>already wrapped</p>');
    expect(splitStandardParagraphs('First\n\n<blockquote>Quoted</blockquote>\n\nSecond')).toBe(
      '<p>First</p>\n<blockquote>Quoted</blockquote>\n<p>Second</p>'
    );
  });
});

describe('renderTelegramDom', () => {
  const lightCtx: RenderCtx = {
    isDark: false,
    posterUrl: 'https://cdn.example.com/poster.jpg',
    renderedTopPoster: false,
  };
  const darkCtx: RenderCtx = {
    isDark: true,
    posterUrl: 'https://cdn.example.com/poster.jpg',
    renderedTopPoster: false,
  };

  it('renders line breaks only when preserveBreaks is enabled', () => {
    expect(renderTextWithNewlines('a\nb', 'k', false)).toBe('a\nb');
    const { container } = render(<div>{renderTextWithNewlines('line1\nline2', 'k', true)}</div>);
    expect(container.querySelectorAll('br')).toHaveLength(1);
    expect(container.textContent).toBe('line1line2');
  });

  it('renders inline images, ordered lists, headings, custom tags, and dark tables', () => {
    const html = [
      '<h1>一级标题</h1>',
      '<img src="tg://poster" alt="内嵌封面" />',
      '<p>第一行<br/>第二行</p>',
      '<ol><li>步骤一</li><li>步骤二</li></ol>',
      '<details><p>无摘要详情内容</p></details>',
      '<table bordered striped><tr><th>列A</th><th>列B</th></tr><tr><td>标签</td><td>值</td></tr><tr><td>标签2</td><td>值2</td></tr></table>',
      '<tg-button-row><tg-button style="success">无链接按钮</tg-button><tg-button style="danger" url="https://example.com">删除</tg-button></tg-button-row>',
      '<tg-button-row></tg-button-row>',
      '<custom-tag>自定义标签</custom-tag>',
    ].join('');

    const { container } = renderHtml(html, darkCtx, true);
    expect(screen.getByText('一级标题')).toHaveClass('text-[16px]');
    expect(screen.getByAltText('内嵌封面')).toHaveAttribute(
      'src',
      'https://cdn.example.com/poster.jpg'
    );
    expect(screen.getByText('步骤一')).toBeInTheDocument();
    expect(screen.getByText('展开详情')).toBeInTheDocument();
    expect(screen.getByText('无摘要详情内容')).toBeInTheDocument();
    expect(screen.getByText('无链接按钮')).toBeInTheDocument();
    expect(screen.getByText('删除')).toBeInTheDocument();
    expect(screen.getByText('自定义标签')).toBeInTheDocument();
    expect(container.querySelector('ol')).toHaveClass('list-decimal');
  });

  it('omits inline images when top poster is already rendered or src is invalid', () => {
    const { container } = renderHtml(
      '<img src="tg://poster" alt="隐藏封面" /><img src="javascript:bad" alt="非法封面" />',
      { ...lightCtx, renderedTopPoster: true }
    );
    expect(container.querySelectorAll('img')).toHaveLength(0);

    const { container: invalidContainer } = renderHtml(
      '<img src="javascript:bad" alt="非法封面" />',
      lightCtx
    );
    expect(invalidContainer.querySelectorAll('img')).toHaveLength(0);
  });

  it('renders dark-mode inline elements, blocks preview link navigation, and toggles spoiler via keyboard', () => {
    const darkCtx: RenderCtx = { isDark: true, posterUrl: null, renderedTopPoster: false };
    const { container } = renderHtml(
      '<em>斜体</em><mark>高亮</mark><code>inline</code><a href="https://example.com">外链</a><tg-time>09:46</tg-time><tg-spoiler>键盘剧透</tg-spoiler>',
      darkCtx
    );

    expect(container.querySelector('em')).toHaveClass('text-slate-300');
    expect(container.querySelector('mark')).toHaveClass('text-amber-200');
    expect(container.querySelector('code')).toHaveClass('text-[#9bd1ff]');

    const link = screen.getByRole('link', { name: '外链' });
    expect(link).toHaveClass('text-emerald-300');
    const clickEvent = new MouseEvent('click', { bubbles: true, cancelable: true });
    link.dispatchEvent(clickEvent);
    expect(clickEvent.defaultPrevented).toBe(true);

    const timeEl = screen.getByText('09:46');
    expect(timeEl).not.toHaveAttribute('title');

    const spoiler = screen.getByRole('button', { name: /键盘剧透/ });
    expect(spoiler).toHaveAttribute('aria-pressed', 'false');
    fireEvent.keyDown(spoiler, { key: 'Enter' });
    expect(spoiler).toHaveAttribute('aria-pressed', 'true');
    fireEvent.keyDown(spoiler, { key: ' ' });
    expect(spoiler).toHaveAttribute('aria-pressed', 'false');
  });
});
