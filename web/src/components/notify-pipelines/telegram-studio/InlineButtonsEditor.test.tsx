import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { hasUnsafeTelegramButtonUrl, sanitizeButtonsDraft } from './draft-helpers/buttonHelpers';
import { InlineButtonsEditor } from './InlineButtonsEditor';
import {
  MAX_INLINE_BUTTONS_PER_ROW,
  MAX_INLINE_BUTTON_ROWS,
  canAddButtonInRow,
  canAddButtonRow,
  getQuickUrlChips,
} from './inlineButtonsEditorHelpers';

describe('inlineButtonsEditorHelpers', () => {
  it('enforces row and per-row button limits and returns event-specific quick URL chips', () => {
    expect(canAddButtonRow(0)).toBe(true);
    expect(canAddButtonRow(MAX_INLINE_BUTTON_ROWS - 1)).toBe(true);
    expect(canAddButtonRow(MAX_INLINE_BUTTON_ROWS)).toBe(false);

    expect(canAddButtonInRow(0)).toBe(true);
    expect(canAddButtonInRow(MAX_INLINE_BUTTONS_PER_ROW - 1)).toBe(true);
    expect(canAddButtonInRow(MAX_INLINE_BUTTONS_PER_ROW)).toBe(false);

    expect(getQuickUrlChips('emby_event').map((chip) => chip.token)).toEqual([
      '{{emby_url}}',
      '{{tmdb_url}}',
      '{{imdb_url}}',
    ]);
    expect(getQuickUrlChips('realtime_strm')).toEqual([]);
  });
});

describe('InlineButtonsEditor', () => {
  it('renders empty state and disabled warning banner and triggers row creation', async () => {
    const user = userEvent.setup();
    const onAddRow = vi.fn();

    render(
      <InlineButtonsEditor
        event="realtime_strm"
        viewMode="code"
        buttonsDraft={[]}
        inlineButtonsDisabled
        onAddRow={onAddRow}
        onAddButtonInRow={vi.fn()}
        onUpdateField={vi.fn()}
        onRemoveButton={vi.fn()}
        onRemoveRow={vi.fn()}
      />
    );

    expect(screen.getByText(/当前通道的「内联按钮」总开关处于关闭状态/)).toBeInTheDocument();
    expect(screen.getByText(/当前事件未配置底部按钮/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '添加第一行按钮' }));
    await user.click(screen.getByRole('button', { name: '添加一行' }));
    expect(onAddRow).toHaveBeenCalledTimes(2);
  });

  it('edits button text, url, style, Emby quick chips, and handles row/button actions', async () => {
    const user = userEvent.setup();
    const onAddButtonInRow = vi.fn();
    const onUpdateField = vi.fn();
    const onRemoveButton = vi.fn();
    const onRemoveRow = vi.fn();

    render(
      <InlineButtonsEditor
        event="emby_event"
        viewMode="split"
        buttonsDraft={[[{ text: '播放', url: '{{emby_url}}', style: '' }]]}
        inlineButtonsDisabled={false}
        onAddRow={vi.fn()}
        onAddButtonInRow={onAddButtonInRow}
        onUpdateField={onUpdateField}
        onRemoveButton={onRemoveButton}
        onRemoveRow={onRemoveRow}
      />
    );

    const textInput = screen.getByLabelText('第 1 行按钮 1 文字');
    fireEvent.change(textInput, { target: { value: '立即播放' } });
    expect(onUpdateField).toHaveBeenCalledWith(0, 0, { text: '立即播放' });

    const urlInput = screen.getByLabelText('第 1 行按钮 1 链接');
    fireEvent.change(urlInput, { target: { value: 'https://emby.test' } });
    expect(onUpdateField).toHaveBeenCalledWith(0, 0, { url: 'https://emby.test' });

    await user.click(screen.getByRole('button', { name: '主色蓝' }));
    expect(onUpdateField).toHaveBeenCalledWith(0, 0, { style: 'primary' });

    await user.click(screen.getByRole('button', { name: '填入 TMDB' }));
    expect(onUpdateField).toHaveBeenCalledWith(0, 0, { url: '{{tmdb_url}}' });

    await user.click(screen.getByRole('button', { name: '同行加按钮' }));
    expect(onAddButtonInRow).toHaveBeenCalledWith(0);

    await user.click(screen.getByRole('button', { name: '删除第 1 行按钮 1' }));
    expect(onRemoveButton).toHaveBeenCalledWith(0, 0);

    await user.click(screen.getByRole('button', { name: '删行' }));
    expect(onRemoveRow).toHaveBeenCalledWith(0);
  });

  it('hides add-in-row button at 4 buttons and omits Emby quick chips for non-emby events', () => {
    render(
      <InlineButtonsEditor
        event="realtime_strm"
        viewMode="split"
        buttonsDraft={[
          [
            { text: '按钮1', url: 'https://one.test', style: '' },
            { text: '按钮2', url: 'https://two.test', style: 'primary' },
            { text: '按钮3', url: 'https://three.test', style: 'success' },
            { text: '按钮4', url: 'https://four.test', style: 'danger' },
          ],
        ]}
        inlineButtonsDisabled={false}
        onAddRow={vi.fn()}
        onAddButtonInRow={vi.fn()}
        onUpdateField={vi.fn()}
        onRemoveButton={vi.fn()}
        onRemoveRow={vi.fn()}
      />
    );

    expect(screen.getByText('第 1 行（4 / 4）')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '同行加按钮' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /填入/ })).not.toBeInTheDocument();
  });

  it('flags unsafe button URL schemes with aria-invalid, accepts conditional/spaced templates, and does not silently drop buttons', () => {
    const conditionalUrl = '{{#if emby_url}}{{emby_url}}{{else}}{{tmdb_url}}{{/if}}';
    const spacedUrl = '{{ emby_url }}';
    render(
      <InlineButtonsEditor
        event="emby_event"
        viewMode="split"
        buttonsDraft={[
          [
            { text: '危险链接', url: 'javascript:alert(1)', style: '' },
            { text: '条件链接', url: conditionalUrl, style: 'primary' },
            { text: '空格变量', url: spacedUrl, style: '' },
          ],
        ]}
        inlineButtonsDisabled={false}
        onAddRow={vi.fn()}
        onAddButtonInRow={vi.fn()}
        onUpdateField={vi.fn()}
        onRemoveButton={vi.fn()}
        onRemoveRow={vi.fn()}
      />
    );

    const unsafeUrlInput = screen.getByLabelText('第 1 行按钮 1 链接');
    expect(unsafeUrlInput).toHaveAttribute('aria-invalid', 'true');
    const errorId = unsafeUrlInput.getAttribute('aria-describedby');
    expect(errorId).toBeTruthy();
    expect(screen.getByRole('alert')).toHaveAttribute('id', errorId);
    expect(screen.getByRole('alert')).toHaveTextContent('按钮链接仅支持');

    expect(screen.getByLabelText('第 1 行按钮 2 链接')).not.toHaveAttribute('aria-invalid');
    expect(screen.getByLabelText('第 1 行按钮 3 链接')).not.toHaveAttribute('aria-invalid');

    const rows = [
      [
        { text: '危险链接', url: 'javascript:alert(1)', style: '' },
        { text: '条件链接', url: conditionalUrl, style: 'primary' },
        { text: '空格变量', url: spacedUrl, style: '' },
      ],
    ];
    expect(hasUnsafeTelegramButtonUrl(rows)).toBe(true);
    expect(hasUnsafeTelegramButtonUrl([[rows[0][1], rows[0][2]]])).toBe(false);
    expect(sanitizeButtonsDraft(rows)).toEqual(rows);
  });
});
