import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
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
    await user.click(screen.getByRole('button', { name: /自动封面/ }));
    expect(screen.getByRole('button', { name: /电影画报/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /切换暗色气泡/ }));
    expect(screen.getByRole('button', { name: /切换浅色气泡/ })).toBeInTheDocument();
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
    const notify = vi.fn();

    render(
      <TelegramTemplateStudioModal
        open
        event="emby_event"
        initialTab="rich"
        telegramConfig={makeTelegramConfig()}
        onApply={onApply}
        onClose={onClose}
        notify={notify}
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
});
