import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { FmRenameTemplateToken } from '../../../types/filemanager';
import { DEFAULT_TEMPLATE_TOKENS } from './renameTemplateHelpers';
import { RenameTemplateBuilder } from './RenameTemplateBuilder';

function BuilderHarness({
  initialTokens = DEFAULT_TEMPLATE_TOKENS,
  initialOverrides = {},
  initialEpOffset = 0,
  initialEpPad = 2,
}: {
  initialTokens?: FmRenameTemplateToken[];
  initialOverrides?: Record<string, string>;
  initialEpOffset?: number;
  initialEpPad?: number;
}) {
  const [tokens, setTokens] = useState<FmRenameTemplateToken[]>(initialTokens);
  const [overrides, setOverrides] = useState<Record<string, string>>(initialOverrides);
  const [epOffset, setEpOffset] = useState(initialEpOffset);
  const [epPad, setEpPad] = useState(initialEpPad);

  return (
    <div>
      <button type="button">外部元素</button>
      <RenameTemplateBuilder
        tokens={tokens}
        fieldOverrides={overrides}
        epOffset={epOffset}
        epPad={epPad}
        onChangeTokens={setTokens}
        onChangeOverrides={setOverrides}
        onChangeEpOffset={setEpOffset}
        onChangeEpPad={setEpPad}
      />
      <output data-testid="tokens-json">{JSON.stringify(tokens)}</output>
      <output data-testid="overrides-json">{JSON.stringify(overrides)}</output>
      <output data-testid="ep-meta">{`${epOffset}:${epPad}`}</output>
    </div>
  );
}

describe('RenameTemplateBuilder', () => {
  it('dismisses variable popover on Escape with stopPropagation and outside click while restoring focus', async () => {
    const user = userEvent.setup();
    const outerKeyDown = vi.fn();
    document.addEventListener('keydown', outerKeyDown);

    try {
      render(<BuilderHarness />);

      const trigger = screen.getByRole('button', { name: /插入变量/ });
      await user.click(trigger);
      expect(trigger).toHaveAttribute('aria-expanded', 'true');
      expect(screen.getByRole('button', { name: /片源/ })).toBeInTheDocument();

      await user.keyboard('{Escape}');
      expect(trigger).toHaveAttribute('aria-expanded', 'false');
      expect(trigger).toHaveFocus();
      expect(outerKeyDown).not.toHaveBeenCalled();

      await user.click(trigger);
      expect(trigger).toHaveAttribute('aria-expanded', 'true');
      fireEvent.mouseDown(screen.getByRole('button', { name: '外部元素' }));
      expect(trigger).toHaveAttribute('aria-expanded', 'false');
    } finally {
      document.removeEventListener('keydown', outerKeyDown);
    }
  });

  it('inserts field and text tokens, edits chip properties, and applies presets', async () => {
    const user = userEvent.setup();
    render(<BuilderHarness />);

    await user.click(screen.getByRole('button', { name: '电影标准' }));
    const afterPreset = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterPreset.some((t) => t.kind === 'text')).toBe(false);

    await user.click(screen.getByRole('button', { name: /插入变量/ }));
    await user.click(screen.getByRole('button', { name: /片源/ }));
    const afterField = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterField[afterField.length - 1].value).toBe('ext');
    expect(afterField[afterField.length - 2].value).toBe('source');

    await user.click(screen.getByRole('button', { name: '插入分隔符：空格-空格' }));
    const textInput = screen.getByLabelText('固定文本内容');
    await user.clear(textInput);
    await user.type(textInput, ' _ ');
    const afterTextEdit = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterTextEdit.some((t) => t.kind === 'text' && t.value === ' _ ')).toBe(true);

    const yearChip = screen.getByRole('button', {
      name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/,
    });
    expect(yearChip).not.toHaveAttribute('aria-label');
    expect(yearChip.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    await user.click(yearChip);
    const prefixInput = screen.getByLabelText('积木前缀连接符');
    const suffixInput = screen.getByLabelText('积木后缀连接符');
    await user.clear(prefixInput);
    await user.type(prefixInput, ' [[');
    await user.clear(suffixInput);
    await user.type(suffixInput, ']');
    await user.click(screen.getByLabelText('空值自动省略（虚线）'));

    const afterFieldEdit = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    const editedYear = afterFieldEdit.find((t) => t.value === 'year');
    expect(editedYear).toMatchObject({ prefix: ' [', suffix: ']', optional: false });

    // Deselect chip by clicking again
    await user.click(
      screen.getByRole('button', { name: /^变量积木：\s*␣\[\s*年份\s*\]\s*（必填）$/ })
    );
    expect(screen.queryByLabelText('积木前缀连接符')).not.toBeInTheDocument();
  });

  it('reorders and deletes chips with keyboard focus restoration and mobile 44px touch targets', async () => {
    const user = userEvent.setup();
    render(
      <BuilderHarness
        initialTokens={[
          { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
          { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
          { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
        ]}
      />
    );

    const yearChip = screen.getByRole('button', {
      name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/,
    });
    await user.click(yearChip);

    const moveLeftBtn = screen.getByRole('button', { name: '向左移动积木' });
    const moveRightBtn = screen.getByRole('button', { name: '向右移动积木' });
    const deleteBtn = screen.getByRole('button', { name: '删除积木' });

    for (const btn of [moveLeftBtn, moveRightBtn, deleteBtn]) {
      expect(btn.className).toContain('max-lg:min-h-[44px]');
      expect(btn.className).toContain('max-lg:min-w-[44px]');
    }

    await user.click(moveLeftBtn);
    const afterLeft = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterLeft.map((t) => t.value)).toEqual(['year', 'title', 'ext']);
    expect(
      screen.getByRole('button', { name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/ })
    ).toHaveFocus();

    await user.click(screen.getByRole('button', { name: '向右移动积木' }));
    const afterRight = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterRight.map((t) => t.value)).toEqual(['title', 'year', 'ext']);
    expect(
      screen.getByRole('button', { name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/ })
    ).toHaveFocus();

    await user.click(screen.getByRole('button', { name: '删除积木' }));
    expect(
      screen.getByRole('button', { name: /^变量积木：\s*文件扩展名\s*（必填）$/ })
    ).toHaveFocus();

    // Delete remaining chips until empty and verify focus returns to trigger
    await user.click(screen.getByRole('button', { name: /^变量积木：\s*标题\s*（必填）$/ }));
    await user.click(screen.getByRole('button', { name: '删除积木' }));
    await user.click(screen.getByRole('button', { name: /^变量积木：\s*文件扩展名\s*（必填）$/ }));
    await user.click(screen.getByRole('button', { name: '删除积木' }));
    expect(screen.getByRole('button', { name: /插入变量/ })).toHaveFocus();
  });

  it('sets dataTransfer text/plain on dragStart for Firefox compatibility and reorders on drop', () => {
    render(
      <BuilderHarness
        initialTokens={[
          { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
          { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
          { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
        ]}
      />
    );

    const titleChip = screen.getByRole('button', { name: /^变量积木：\s*标题\s*（必填）$/ });
    const extChip = screen.getByRole('button', { name: /^变量积木：\s*文件扩展名\s*（必填）$/ });

    const setData = vi.fn();
    const getData = vi.fn(() => '0');
    fireEvent.dragStart(titleChip, { dataTransfer: { setData, getData } });
    expect(setData).toHaveBeenCalledWith('text/plain', '0');

    fireEvent.dragOver(extChip);
    fireEvent.drop(extChip, { dataTransfer: { setData, getData } });
    fireEvent.dragEnd(titleChip);

    const afterDrop = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterDrop.map((t) => t.value)).toEqual(['year', 'ext', 'title']);
  });

  it('ignores out-of-bounds or invalid external drag-drop payloads without crashing', () => {
    render(
      <BuilderHarness
        initialTokens={[
          { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
          { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
          { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
        ]}
      />
    );

    const yearChip = screen.getByRole('button', {
      name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/,
    });
    for (const payload of ['99', '-1', '   ', 'not-a-number', '1.5']) {
      fireEvent.drop(yearChip, {
        dataTransfer: { getData: () => payload },
      });
    }

    const afterDrops = JSON.parse(
      screen.getByTestId('tokens-json').textContent ?? '[]'
    ) as FmRenameTemplateToken[];
    expect(afterDrops.map((t) => t.value)).toEqual(['title', 'year', 'ext']);
    expect(
      screen.getByRole('button', { name: /^变量积木：\s*标题\s*（必填）$/ })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /^变量积木：\s*文件扩展名\s*（必填）$/ })
    ).toBeInTheDocument();
  });

  it('updates field overrides, clears overrides, adjusts episode offset/pad, and passes axe-core', async () => {
    const user = userEvent.setup();
    const { container } = render(<BuilderHarness />);

    await user.type(screen.getByLabelText('标题'), 'Frieren');
    expect(screen.getByTestId('overrides-json').textContent).toContain('"title":"Frieren"');

    const clearBtn = screen.getByRole('button', { name: /清空手动值/ });
    await user.click(clearBtn);
    expect(screen.getByTestId('overrides-json').textContent).toBe('{}');

    fireEvent.change(screen.getByLabelText('集数偏移'), { target: { value: '3' } });
    fireEvent.change(screen.getByLabelText('补零位数'), { target: { value: '4' } });
    expect(screen.getByTestId('ep-meta').textContent).toBe('3:4');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('includes visible S and E prefixes in field chip accessible names without aria-label overrides', async () => {
    const { container } = render(
      <BuilderHarness
        initialTokens={[
          { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
          { kind: 'field', value: 'season', prefix: 'S', suffix: '', optional: true },
          { kind: 'field', value: 'episode', prefix: 'E', suffix: '', optional: true },
        ]}
      />
    );

    const seasonChip = screen.getByRole('button', { name: /^变量积木：\s*S\s+季号\s*（可选）$/ });
    const episodeChip = screen.getByRole('button', { name: /^变量积木：\s*E\s+集数\s*（可选）$/ });

    for (const chip of [seasonChip, episodeChip]) {
      expect(chip).not.toHaveAttribute('aria-label');
      expect(chip.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    }

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('uses defined surface-subtle tokens instead of undefined surface-base classes across controls', async () => {
    const user = userEvent.setup();
    const { container } = render(
      <BuilderHarness
        initialTokens={[
          { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
          { kind: 'text', value: ' - ' },
          { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
        ]}
      />
    );

    expect(container.innerHTML).not.toContain('bg-surface-base');
    expect(container.innerHTML).not.toContain('ring-offset-surface-base');

    const yearChip = screen.getByRole('button', {
      name: /^变量积木：\s*␣\(\s*年份\s*\)\s*（可选）$/,
    });
    await user.click(yearChip);

    expect(yearChip).toHaveClass('ring-offset-surface-subtle');
    expect(yearChip.className).not.toContain('ring-offset-surface-base');
    expect(screen.getByLabelText('积木前缀连接符')).toHaveClass('bg-surface-subtle');
    expect(screen.getByLabelText('积木后缀连接符')).toHaveClass('bg-surface-subtle');
    expect(screen.getByRole('button', { name: '向左移动积木' })).toHaveClass('bg-surface-subtle');
    expect(screen.getByRole('button', { name: '向右移动积木' })).toHaveClass('bg-surface-subtle');
    expect(container.innerHTML).not.toContain('bg-surface-base');
    expect(container.innerHTML).not.toContain('ring-offset-surface-base');

    const sepChip = screen.getByRole('button', { name: /固定分隔符：.*-/ });
    await user.click(sepChip);
    expect(screen.getByLabelText('固定文本内容')).toHaveClass('bg-surface-subtle');
    expect(container.innerHTML).not.toContain('bg-surface-base');
  });

  it('supports keyboard navigation, aria-controls, and focus restoration in variable insert popover', async () => {
    const user = userEvent.setup();
    render(<BuilderHarness />);

    const trigger = screen.getByRole('button', { name: /插入变量/ });
    const controlsId = trigger.getAttribute('aria-controls');
    expect(controlsId).toBeTruthy();

    trigger.focus();
    await user.keyboard('{ArrowDown}');
    expect(trigger).toHaveAttribute('aria-expanded', 'true');

    const group = screen.getByRole('group', { name: '可插入的变量列表' });
    expect(group).toHaveAttribute('id', controlsId);

    const options = Array.from(group.querySelectorAll('button'));
    expect(options.length).toBeGreaterThan(3);
    expect(options[0]).toHaveFocus();

    await user.keyboard('{ArrowRight}');
    expect(options[1]).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(options[3]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(options[1]).toHaveFocus();

    await user.keyboard('{ArrowLeft}');
    expect(options[0]).toHaveFocus();

    await user.keyboard('{End}');
    expect(options[options.length - 1]).toHaveFocus();

    await user.keyboard('{Home}');
    expect(options[0]).toHaveFocus();

    await user.keyboard('{Tab}');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');

    await user.click(trigger);
    await user.click(screen.getByRole('button', { name: /片源/ }));
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(trigger).toHaveFocus();
  });
});
