import { useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { btnPrimaryCls } from '../ui/styles';
import { highlightTelegramTemplate } from './telegramCodeHighlight';
import { TelegramRichPreview } from './TelegramRichPreview';
import { TelegramTemplateStudioModal } from './TelegramTemplateStudioModal';
import type { TelegramConfig } from './types';

vi.mock('../../api/integrations', () => ({
  integrationsApi: {
    validateTelegramTemplate: vi.fn(),
    transpileTelegramTemplate: vi.fn(),
    testTelegramTemplate: vi.fn(),
  },
}));

const mockedApi = vi.mocked(integrationsApi);

function makeTelegramConfig(overrides: Partial<TelegramConfig> = {}): TelegramConfig {
  return {
    enabled: true,
    bot_token: '123:abc',
    chat_id: '-100123456',
    user_whitelist: '',
    use_google_proxy: false,
    notify_realtime_strm: true,
    notify_sync_task: true,
    notify_emby_event: true,
    notify_circuit_breaker: true,
    filter_words: '',
    parse_mode: 'rich',
    template_preset: 'compact',
    enable_inline_buttons: true,
    custom_templates: {},
    custom_rich_templates: {},
    ...overrides,
  };
}

describe('TelegramRichPreview', () => {
  it('renders rich tables, details, diff code blocks, inline formatting, spoilers, and sanitizes unsafe links', async () => {
    const user = userEvent.setup();
    const html = [
      '<h2>大标题</h2>',
      '<p><b>📺 <a href="javascript:alert(1)">恶意链接</a></b> · <a href="https://emby.example.com">安全链接</a></p>',
      '<p><i>斜体</i> <u>下划线</u> <s>删除线</s> <mark>高亮</mark> <tg-spoiler>隐藏剧透</tg-spoiler> <tg-time unix="1797299168">2026-12-15 09:46</tg-time></p>',
      '<table bordered striped compact><tr><th>字段</th><th>值</th></tr><tr><td>📂 媒体库</td><td><b>动漫番剧</b></td></tr></table>',
      '<details><summary>📁 变更明细</summary><pre><code class="language-diff">📁 葬送的芙莉莲\n+ S04E05.strm\n- old.strm</code></pre></details>',
      '<blockquote>引用文本</blockquote>',
      '<ul><li>列表项一</li><li>列表项二</li></ul>',
      '<hr/>',
      '<tg-button-row><tg-button type="url" style="primary" url="https://emby.example.com">立即播放</tg-button></tg-button-row>',
      '<footer>🕒 2026-12-15 · Emby</footer>',
    ].join('\n');

    render(
      <TelegramRichPreview
        htmlText={html}
        parseMode="rich"
        isEmbyEvent
        showEmbyButtons
        posterTitle="葬送的芙莉莲"
      />
    );

    expect(screen.getByAltText('Emby 媒体封面预览')).toBeInTheDocument();
    expect(screen.getByText('大标题')).toBeInTheDocument();
    expect(screen.getByText('动漫番剧')).toBeInTheDocument();
    expect(screen.getByText('引用文本')).toBeInTheDocument();
    expect(screen.getByText('列表项一')).toBeInTheDocument();
    expect(screen.getByText('立即播放')).toBeInTheDocument();
    expect(screen.getByText('▶️ 在 Emby 中播放')).toBeInTheDocument();

    const unsafeAnchor = screen.getByText('恶意链接').closest('a');
    expect(unsafeAnchor).toHaveAttribute('href', '#');
    const safeAnchor = screen.getByText('安全链接').closest('a');
    expect(safeAnchor).toHaveAttribute('href', 'https://emby.example.com');

    const spoiler = screen.getByTitle('点击查看剧透');
    await user.click(spoiler);
    expect(screen.getByTitle('点击隐藏剧透')).toBeInTheDocument();
  });

  it('renders standard mode, interactive expandable quote, device width, poster, and bubble theme switches', async () => {
    const user = userEvent.setup();
    render(
      <TelegramRichPreview
        htmlText={
          '<b>⚡ 实时同步</b>\n\n<blockquote expandable>折叠内容段落</blockquote>\n\n<pre><code class="language-diff">+ a.strm\n- b.strm</code></pre>'
        }
        parseMode="standard"
        isEmbyEvent
        showEmbyButtons={false}
        scenarioKey="episode"
      />
    );
    expect(screen.getByText('折叠内容段落')).toBeInTheDocument();
    expect(screen.getByText('+ a.strm')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /展开全部/ }));
    expect(screen.getByRole('button', { name: /收起引用/ })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /手机/ }));
    await user.click(screen.getByRole('button', { name: /桌面/ }));
    await user.click(screen.getByRole('button', { name: /切换暗色气泡/ }));
    expect(screen.getByRole('button', { name: /切换浅色气泡/ })).toBeInTheDocument();
  });

  it('uses WCAG AA contrast classes for muted metadata and empty fallback in light and dark themes', async () => {
    const user = userEvent.setup();
    const html = [
      '<p><s>旧版本</s></p>',
      '<pre><code class="language-diff">+ added.strm</code></pre>',
      '<footer>2026-12-15 · Emby</footer>',
    ].join('\n');

    const { rerender } = render(
      <TelegramRichPreview
        htmlText={html}
        parseMode="rich"
        isEmbyEvent={false}
        showEmbyButtons={false}
      />
    );

    expect(screen.getByText('diff')).toHaveClass('text-slate-600');
    expect(screen.getByText('旧版本')).toHaveClass('text-slate-600');
    expect(screen.getByText('2026-12-15 · Emby')).toHaveClass('text-slate-600');
    expect(screen.getByText('09:46').parentElement).toHaveClass('text-slate-600');

    await user.click(screen.getByRole('button', { name: /切换暗色气泡/ }));
    expect(screen.getByText('diff')).toHaveClass('text-[#7a90a8]');
    expect(screen.getByText('旧版本')).toHaveClass('text-slate-400');
    expect(screen.getByText('2026-12-15 · Emby')).toHaveClass('text-[#7b93ab]');
    expect(screen.getByText('09:46').parentElement).toHaveClass('text-[#8ea5bc]');

    rerender(
      <TelegramRichPreview
        htmlText="   "
        parseMode="rich"
        isEmbyEvent={false}
        showEmbyButtons={false}
      />
    );
    const darkFallback = screen.getByText('模板内容为空');
    expect(darkFallback).toHaveClass('text-[#8ea5bc]');
    expect(darkFallback).not.toHaveClass('opacity-60');

    await user.click(screen.getByRole('button', { name: /切换浅色气泡/ }));
    const lightFallback = screen.getByText('模板内容为空');
    expect(lightFallback).toHaveClass('text-slate-600');
    expect(lightFallback).not.toHaveClass('opacity-60');
  });

  it('uses calibrated off-white text-[#ebecf0] instead of pure text-white on dark preview headings and active toggles', async () => {
    const user = userEvent.setup();
    const onPosterStyleChange = vi.fn();

    const { rerender } = render(
      <TelegramRichPreview
        htmlText="<h2>暗色预览标题</h2><p>正文内容</p>"
        parseMode="rich"
        isEmbyEvent
        showEmbyButtons={false}
        posterStyle="backdrop"
        onPosterStyleChange={onPosterStyleChange}
      />
    );

    await user.click(screen.getByRole('button', { name: /切换暗色气泡/ }));

    const heading = screen.getByText('暗色预览标题');
    expect(heading).toHaveClass('text-[#ebecf0]');
    expect(heading).not.toHaveClass('text-white');

    const desktopToggle = screen.getByRole('button', { name: /桌面/ });
    expect(desktopToggle).toHaveClass('text-[#ebecf0]');
    expect(desktopToggle).not.toHaveClass('text-white');

    const mobileToggle = screen.getByRole('button', { name: /手机/ });
    await user.click(mobileToggle);
    expect(mobileToggle).toHaveClass('text-[#ebecf0]');
    expect(mobileToggle).not.toHaveClass('text-white');

    const backdropToggle = screen.getByRole('button', { name: /横版/ });
    expect(backdropToggle).toHaveClass('text-[#ebecf0]');
    expect(backdropToggle).not.toHaveClass('text-white');

    rerender(
      <TelegramRichPreview
        htmlText="<h2>暗色预览标题</h2><p>正文内容</p>"
        parseMode="rich"
        isEmbyEvent
        showEmbyButtons={false}
        posterStyle="poster"
        onPosterStyleChange={onPosterStyleChange}
      />
    );

    const posterToggle = screen.getByRole('button', { name: /竖版/ });
    expect(posterToggle).toHaveClass('text-[#ebecf0]');
    expect(posterToggle).not.toHaveClass('text-white');
  });
});

describe('highlightTelegramTemplate and btnPrimaryCls contrast tokens', () => {
  it('applies WCAG AA contrast classes to tag delimiters, tag names, and control-flow tokens', () => {
    const source = '{{#if title}}<a href="https://example.com">{{title}}</a>{{/if}}';
    const { container } = render(<pre>{highlightTelegramTemplate(source)}</pre>);

    const spans = Array.from(container.querySelectorAll('span'));
    const openDelim = spans.find((el) => el.textContent === '<');
    const closeDelim = spans.find((el) => el.textContent === '>');
    const tagName = spans.find((el) => el.textContent === 'a');
    const attrName = spans.find((el) => el.textContent === 'href');
    const attrValue = spans.find((el) => el.textContent === '"https://example.com"');
    const ctrlOpen = spans.find((el) => el.textContent === '{{#if title}}');
    const ctrlClose = spans.find((el) => el.textContent === '{{/if}}');
    const variable = spans.find((el) => el.textContent === '{{title}}');

    expect(openDelim).toHaveClass('text-slate-600', 'dark:text-slate-400');
    expect(closeDelim).toHaveClass('text-slate-600', 'dark:text-slate-400');
    expect(tagName).toHaveClass('text-sky-700', 'dark:text-sky-400');
    expect(attrName).toHaveClass('text-violet-600', 'dark:text-violet-300');
    expect(attrValue).toHaveClass('text-emerald-700', 'dark:text-emerald-300');
    expect(ctrlOpen).toHaveClass('text-fuchsia-700', 'dark:text-fuchsia-400');
    expect(ctrlClose).toHaveClass('text-fuchsia-700', 'dark:text-fuchsia-400');
    expect(variable).toHaveClass('text-amber-700', 'dark:text-amber-300');
  });

  it('keeps btnPrimaryCls free of transition-all so opacity snaps immediately when enabled', () => {
    expect(btnPrimaryCls).not.toContain('transition-all');
    expect(btnPrimaryCls).not.toMatch(/transition-\[[^\]]*opacity[^\]]*\]/);
  });
});

describe('TelegramTemplateStudioModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockedApi.validateTelegramTemplate.mockResolvedValue({
      valid: true,
      standard_errors: [],
      rich_errors: [],
      warnings: [{ line: 1, column: 1, severity: 'warning', message: '示例提示', target: 'rich' }],
      previews: [],
    });
    mockedApi.transpileTelegramTemplate.mockResolvedValue({
      rich_html: '<p><b>转译结果</b></p>',
    });
    mockedApi.testTelegramTemplate.mockResolvedValue({
      message: '已推送测试消息',
    });
  });

  it('validates templates, supports toolbar/variable insertion, transpile, test send, and apply', async () => {
    const user = userEvent.setup();
    const onApply = vi.fn();
    const onClose = vi.fn();

    render(
      <TelegramTemplateStudioModal
        open
        event="emby_event"
        initialTab="rich"
        telegramConfig={makeTelegramConfig()}
        onApply={onApply}
        onClose={onClose}
      />
    );

    await waitFor(() => {
      expect(screen.getByText('语法检测通过')).toBeInTheDocument();
    });

    await user.click(screen.getByTitle('加粗 <b>...</b>'));
    await user.click(screen.getByText('插入变量'));
    await user.click(screen.getByText('制作组 / 字幕组'));

    await user.click(screen.getByText('语法说明'));
    expect(screen.getByText('Rich Message 全量元素')).toBeInTheDocument();

    await user.click(screen.getByText('按普通模板重新转译'));
    await waitFor(() => {
      expect(mockedApi.transpileTelegramTemplate).toHaveBeenCalled();
    });

    await user.click(screen.getByRole('button', { name: '源码' }));
    await user.click(screen.getByRole('button', { name: '预览' }));
    await user.click(screen.getByRole('button', { name: '分屏' }));

    await user.click(screen.getByRole('button', { name: /测试 · 剧集/ }));
    await waitFor(() => {
      expect(mockedApi.testTelegramTemplate).toHaveBeenCalledWith(
        expect.objectContaining({ event: 'emby_event', scenario: 'episode' })
      );
    });

    await waitFor(() => {
      expect(screen.getByRole('button', { name: '应用模板' })).not.toBeDisabled();
    });
    await user.click(screen.getByRole('button', { name: '应用模板' }));
    expect(onApply).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('surfaces validation errors and API failures instead of false pass', async () => {
    mockedApi.validateTelegramTemplate.mockRejectedValueOnce(new Error('网络中断'));

    render(
      <TelegramTemplateStudioModal
        open
        event="realtime_strm"
        initialTab="standard"
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await waitFor(() => {
      expect(screen.getByText(/校验服务暂不可用：网络中断/)).toBeInTheDocument();
    });
    expect(screen.queryByText('语法检测通过')).not.toBeInTheDocument();

    mockedApi.validateTelegramTemplate.mockResolvedValueOnce({
      valid: false,
      standard_errors: [
        { line: 1, column: 2, severity: 'error', message: '标签未闭合', target: 'standard' },
      ],
      rich_errors: [],
      warnings: [],
      previews: [],
    });

    const editor = screen.getByRole('textbox');
    fireEvent.change(editor, { target: { value: '<b>broken' } });

    await waitFor(() => {
      expect(screen.getByText(/第 1 行第 2 列：标签未闭合/)).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: '应用模板' })).toBeDisabled();
  });

  it('creates a blank named custom template and saves it via onSaveAsTemplate', async () => {
    const user = userEvent.setup();
    const onSaveAsTemplate = vi.fn();
    const onClose = vi.fn();

    render(
      <TelegramTemplateStudioModal
        open
        event="emby_event"
        initialTab="rich"
        startBlank
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onSaveAsTemplate={onSaveAsTemplate}
        onClose={onClose}
      />
    );

    const nameInput = screen.getByLabelText('自定义模板名称');
    await user.clear(nameInput);
    await user.type(nameInput, '我的 4K 追番画报');

    await waitFor(() => {
      expect(screen.getByRole('button', { name: '保存为我的模板并应用' })).not.toBeDisabled();
    });
    await user.click(screen.getByRole('button', { name: '保存为我的模板并应用' }));

    expect(onSaveAsTemplate).toHaveBeenCalledWith(
      expect.objectContaining({
        name: '我的 4K 追番画报',
        event: 'emby_event',
      })
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('allows Tab and Shift+Tab to leave the code editor and supports Ctrl+] / Ctrl+[ indentation', async () => {
    const user = userEvent.setup();

    render(
      <TelegramTemplateStudioModal
        open
        event="realtime_strm"
        initialTab="standard"
        telegramConfig={makeTelegramConfig({
          custom_templates: { realtime_strm: '<b>line1</b>\n<i>line2</i>' },
        })}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText('Tab 切换焦点 · Ctrl+] 缩进')).toBeInTheDocument();

    const editor = screen.getByRole('textbox', {
      name: '普通消息 HTML 源码',
    }) as HTMLTextAreaElement;
    editor.focus();
    expect(document.activeElement).toBe(editor);

    await user.tab();
    expect(document.activeElement).not.toBe(editor);

    await user.tab({ shift: true });
    expect(document.activeElement).toBe(editor);

    editor.setSelectionRange(0, editor.value.length);
    fireEvent.keyDown(editor, { key: ']', ctrlKey: true });
    expect(editor.value).toBe('  <b>line1</b>\n  <i>line2</i>');

    editor.setSelectionRange(0, editor.value.length);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('<b>line1</b>\n<i>line2</i>');
  });

  it('indents and outdents a template starting with a leading newline at index 0 without corrupting it', () => {
    render(
      <TelegramTemplateStudioModal
        open
        event="realtime_strm"
        initialTab="standard"
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const editor = screen.getByRole('textbox', {
      name: '普通消息 HTML 源码',
    }) as HTMLTextAreaElement;

    fireEvent.change(editor, { target: { value: '\n<b>line2</b>' } });
    expect(editor.value).toBe('\n<b>line2</b>');

    // Collapsed cursor at index 0 on a leading-newline template
    editor.focus();
    editor.setSelectionRange(0, 0);
    fireEvent.keyDown(editor, { key: ']', ctrlKey: true });
    expect(editor.value).toBe('  \n<b>line2</b>');

    editor.setSelectionRange(0, 0);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('\n<b>line2</b>');

    // Full selection starting at index 0 on a leading-newline template
    editor.setSelectionRange(0, editor.value.length);
    fireEvent.keyDown(editor, { key: ']', ctrlKey: true });
    expect(editor.value).toBe('  \n  <b>line2</b>');

    editor.setSelectionRange(0, editor.value.length);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('\n<b>line2</b>');
  });

  it('handles indentSelection edge cases: no-op outdent, trailing newline selection, and single-line without newline', () => {
    render(
      <TelegramTemplateStudioModal
        open
        event="realtime_strm"
        initialTab="standard"
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const editor = screen.getByRole('textbox', {
      name: '普通消息 HTML 源码',
    }) as HTMLTextAreaElement;

    // Single-line template without '\n': cursor mid-line, outdent no-op (totalDelta === 0), indent, and tab outdent
    fireEvent.change(editor, { target: { value: '<b>single</b>' } });
    editor.focus();
    editor.setSelectionRange(3, 3);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('<b>single</b>');

    editor.setSelectionRange(3, 3);
    fireEvent.keyDown(editor, { key: ']', ctrlKey: true });
    expect(editor.value).toBe('  <b>single</b>');

    fireEvent.change(editor, { target: { value: '\t<b>tab</b>' } });
    editor.setSelectionRange(2, 2);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('<b>tab</b>');

    // Trailing newline selection: only the first line before '\n' is indented/outdented
    fireEvent.change(editor, { target: { value: '<b>line1</b>\n<i>line2</i>' } });
    editor.setSelectionRange(0, '<b>line1</b>\n'.length);
    fireEvent.keyDown(editor, { key: ']', ctrlKey: true });
    expect(editor.value).toBe('  <b>line1</b>\n<i>line2</i>');

    editor.setSelectionRange(0, '  <b>line1</b>\n'.length);
    fireEvent.keyDown(editor, { key: '[', ctrlKey: true });
    expect(editor.value).toBe('<b>line1</b>\n<i>line2</i>');
  });

  it('portals variable menu inside the modal dialog and keeps focus in the editor after inserting a variable', async () => {
    const user = userEvent.setup();

    render(
      <TelegramTemplateStudioModal
        open
        event="emby_event"
        initialTab="rich"
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '通知模板工作台' });
    const editor = screen.getByRole('textbox', {
      name: 'Rich Message HTML 源码',
    }) as HTMLTextAreaElement;
    const varMenuBtn = screen.getByRole('button', { name: /插入变量/ });

    await user.click(varMenuBtn);
    const menu = screen.getByRole('menu', { name: '插入模板变量' });
    expect(dialog.contains(menu)).toBe(true);

    await user.click(screen.getByText('制作组 / 字幕组'));

    await waitFor(() => {
      expect(screen.queryByRole('menu', { name: '插入模板变量' })).not.toBeInTheDocument();
      expect(document.activeElement).toBe(editor);
    });
  });

  it('closes variable menu or syntax help on Escape before closing modal and restores focus to trigger', async () => {
    const user = userEvent.setup();

    function Harness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <button type="button" onClick={() => setOpen(true)}>
            打开工作台
          </button>
          <TelegramTemplateStudioModal
            open={open}
            event="emby_event"
            initialTab="rich"
            telegramConfig={makeTelegramConfig()}
            onApply={vi.fn()}
            onClose={() => setOpen(false)}
          />
        </div>
      );
    }

    render(<Harness />);

    const trigger = screen.getByRole('button', { name: '打开工作台' });
    await user.click(trigger);

    const dialog = screen.getByRole('dialog', { name: '通知模板工作台' });
    expect(dialog).toBeInTheDocument();
    expect(dialog.contains(document.activeElement)).toBe(true);

    const syntaxBtn = screen.getByRole('button', { name: '语法说明' });
    expect(syntaxBtn).toHaveAttribute('aria-expanded', 'false');
    await user.click(syntaxBtn);
    expect(syntaxBtn).toHaveAttribute('aria-expanded', 'true');

    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: '通知模板工作台' })).toBeInTheDocument();
    expect(syntaxBtn).toHaveAttribute('aria-expanded', 'false');

    const varMenuBtn = screen.getByRole('button', { name: /插入变量/ });
    await user.click(varMenuBtn);
    expect(screen.getByRole('menu', { name: '插入模板变量' })).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu', { name: '插入模板变量' })).not.toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: '通知模板工作台' })).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: '通知模板工作台' })).not.toBeInTheDocument();
    expect(document.activeElement).toBe(trigger);
  });

  it('exposes ARIA names on all 19 formatting tools, accessible tabs, toggles, live status, and passes axe checks', async () => {
    render(
      <TelegramTemplateStudioModal
        open
        event="emby_event"
        initialTab="rich"
        telegramConfig={makeTelegramConfig()}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const statusRegion = screen.getByRole('status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveAttribute('aria-atomic', 'true');

    await waitFor(() => {
      expect(statusRegion).toHaveTextContent('语法检测通过');
    });

    const expectedToolLabels = [
      '加粗 <b>...</b>',
      '斜体 <i>...</i>',
      '下划线 <u>...</u>',
      '删除线 <s>...</s>',
      '行内代码 <code>...</code>',
      '荧光高亮 <mark>...</mark>',
      '隐藏防剧透遮罩 <tg-spoiler>...</tg-spoiler>',
      '超链接 <a href="...">...</a>',
      '标题 <h3>...</h3>（任意 Telegram 标题级均可使用）',
      '段落 <p>...</p>',
      '换行 <br>',
      '分隔线 <hr/>',
      '引用块 <blockquote expandable>...</blockquote>',
      '紧凑双列表格 <table bordered striped compact>（可自由扩展列数）',
      '可折叠明细 <details><summary>...</summary>...</details>',
      'Diff 语法高亮代码块',
      '本地时区时间 <tg-time>',
      '内置按钮行 <tg-button-row>',
      '条件渲染块 {{#if var}}...{{else}}...{{/if}}',
    ];
    for (const label of expectedToolLabels) {
      expect(screen.getByRole('button', { name: label })).toBeInTheDocument();
    }

    expect(screen.getByRole('tab', { name: /Rich Message/ })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getByRole('tab', { name: /普通模板/ })).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByRole('group', { name: '视图模式' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '分屏' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('group', { name: '预览场景' })).toBeInTheDocument();

    const dialog = screen.getByRole('dialog', { name: '通知模板工作台' });
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('prompts ConfirmDialog on Escape, backdrop click, and Cancel when dirty, while preserving popover Escape precedence and clean reset', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <TelegramTemplateStudioModal
          open
          event="emby_event"
          initialTab="rich"
          telegramConfig={makeTelegramConfig()}
          onApply={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog', { name: '通知模板工作台' });
    const editor = screen.getByRole('textbox', {
      name: 'Rich Message HTML 源码',
    }) as HTMLTextAreaElement;

    const previewImg = screen.getByAltText('Emby 媒体封面预览') as HTMLImageElement;
    expect(previewImg.getAttribute('src')).toMatch(/^data:image\/svg\+xml;/);
    expect(previewImg.getAttribute('src')).not.toMatch(/^https?:\/\//);

    fireEvent.change(editor, { target: { value: `${editor.value}\n<p>未保存草稿</p>` } });

    const syntaxBtn = screen.getByRole('button', { name: '语法说明' });
    await user.click(syntaxBtn);
    expect(syntaxBtn).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard('{Escape}');
    expect(syntaxBtn).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();

    const varMenuBtn = screen.getByRole('button', { name: /插入变量/ });
    await user.click(varMenuBtn);
    expect(screen.getByRole('menu', { name: '插入模板变量' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu', { name: '插入模板变量' })).not.toBeInTheDocument();
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(await screen.findByText('放弃未保存的修改？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    await waitFor(() => {
      expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
    });
    expect(onClose).not.toHaveBeenCalled();
    expect(editor.value).toContain('未保存草稿');

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByText('放弃未保存的修改？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    await waitFor(() => {
      expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: '恢复预设' }));
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(dialog).toBeInTheDocument();
  });

  it('confirms discard via ConfirmDialog when closing a dirty studio via Cancel', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <TelegramTemplateStudioModal
          open
          event="realtime_strm"
          initialTab="standard"
          telegramConfig={makeTelegramConfig()}
          onApply={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    const editor = screen.getByRole('textbox', { name: '普通消息 HTML 源码' });
    fireEvent.change(editor, { target: { value: '<b>edited</b>' } });

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByText('放弃未保存的修改？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('applies poster style switches live without marking the studio dirty and uses theme-independent light link contrast', async () => {
    const user = userEvent.setup();
    const onPosterStyleChange = vi.fn();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <TelegramTemplateStudioModal
          open
          event="emby_event"
          initialTab="standard"
          telegramConfig={makeTelegramConfig({
            custom_templates: {
              emby_event: '<b>新片入库</b> <a href="https://example.com">立即观看</a>',
            },
          })}
          onPosterStyleChange={onPosterStyleChange}
          onApply={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    const lightLink = screen.getByRole('link', { name: '立即观看' });
    expect(lightLink.className).toContain('text-emerald-700');
    expect(lightLink.className).not.toContain('text-ink-info');

    await user.click(screen.getByRole('button', { name: '切换暗色气泡' }));
    const darkLink = screen.getByRole('link', { name: '立即观看' });
    expect(darkLink.className).toContain('text-emerald-300');

    await user.click(screen.getByRole('button', { name: '竖版' }));
    expect(onPosterStyleChange).toHaveBeenCalledWith('poster');

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('exposes customized tab status with aria-hidden bg-indicator-good dot and sr-only label instead of raw bullet', () => {
    render(
      <ConfirmProvider>
        <TelegramTemplateStudioModal
          open
          event="emby_event"
          initialTab="standard"
          telegramConfig={makeTelegramConfig({
            custom_templates: {
              emby_event: '<b>已自定义普通模板</b>',
            },
          })}
          onApply={vi.fn()}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    const stdTab = screen.getByRole('tab', { name: /普通模板.*已自定义/ });
    expect(stdTab).toBeInTheDocument();
    expect(stdTab.textContent).not.toContain('•');

    const customizedDot = screen.getByTestId('studio-tab-customized-standard');
    expect(customizedDot).toHaveAttribute('aria-hidden', 'true');
    expect(customizedDot).toHaveClass('bg-indicator-good');

    const richTab = screen.getByRole('tab', { name: 'Rich Message' });
    expect(richTab).toBeInTheDocument();
    expect(screen.queryByTestId('studio-tab-customized-rich')).not.toBeInTheDocument();
  });

  it('opens save-as bar with default name and closes variable menu on Escape without closing modal', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <TelegramTemplateStudioModal
          open
          event="emby_event"
          initialTab="standard"
          telegramConfig={makeTelegramConfig()}
          onApply={vi.fn()}
          onSaveAsTemplate={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /另存为模板/ }));
    const nameInput = screen.getByLabelText('自定义模板名称');
    expect(nameInput).toHaveValue('Emby 入库 · 自定义模板');

    const varMenuBtn = screen.getByRole('button', { name: /插入变量/ });
    await user.click(varMenuBtn);
    expect(varMenuBtn).toHaveAttribute('aria-expanded', 'true');

    await user.keyboard('{Escape}');
    expect(varMenuBtn).toHaveAttribute('aria-expanded', 'false');
    expect(onClose).not.toHaveBeenCalled();
  });
});
