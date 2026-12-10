import { createRef, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  FieldInput,
  FieldSelect,
  FieldTextarea,
  FilterSelect,
  FormRow,
  SearchField,
  Switch,
} from './FormControls';

describe('FormControls', () => {
  it('binds FormRow label, hint, and required state to FieldInput, FieldSelect, and FieldTextarea', async () => {
    const inputRef = createRef<HTMLInputElement>();
    const selectRef = createRef<HTMLSelectElement>();
    const textareaRef = createRef<HTMLTextAreaElement>();

    const { container } = render(
      <form>
        <FormRow label="站点地址" required extra="包含协议前缀，如 https://">
          <FieldInput ref={inputRef} defaultValue="https://example.com" />
        </FormRow>
        <FormRow label="日志级别" extra="调整运行日志详细程度">
          <FieldSelect ref={selectRef} defaultValue="info">
            <option value="info">INFO</option>
            <option value="debug">DEBUG</option>
          </FieldSelect>
        </FormRow>
        <FormRow label="排除关键词" required extra="每行一个关键词">
          <FieldTextarea ref={textareaRef} defaultValue="sample" />
        </FormRow>
      </form>
    );

    const urlInput = screen.getByLabelText(/^站点地址/);
    expect(urlInput).toBe(inputRef.current);
    expect(urlInput).toHaveAttribute('aria-required', 'true');
    expect(urlInput).toHaveAccessibleDescription('包含协议前缀，如 https://');

    const levelSelect = screen.getByLabelText('日志级别');
    expect(levelSelect).toBe(selectRef.current);
    expect(levelSelect).not.toHaveAttribute('aria-required');
    expect(levelSelect).toHaveAccessibleDescription('调整运行日志详细程度');

    const keywordsArea = screen.getByLabelText(/^排除关键词/);
    expect(keywordsArea).toBe(textareaRef.current);
    expect(keywordsArea).toHaveAttribute('aria-required', 'true');
    expect(keywordsArea).toHaveAccessibleDescription('每行一个关键词');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders FormRow in group mode with fieldset/legend and does not bind single-control id', async () => {
    const { container } = render(
      <FormRow label="通知事件" group required tip="选择需要推送的事件类型" extra="可同时开启多项">
        <div className="flex gap-4">
          <Switch checked={true} onChange={vi.fn()} label="同步完成" />
          <Switch checked={false} onChange={vi.fn()} label="触发熔断" />
        </div>
      </FormRow>
    );

    const group = screen.getByRole('group', { name: '通知事件（必填）' });
    expect(group.tagName).toBe('FIELDSET');
    expect(group).toHaveAccessibleDescription('可同时开启多项');
    expect(screen.getByRole('button', { name: '通知事件说明' })).toBeInTheDocument();

    const firstSwitch = screen.getByRole('switch', { name: '同步完成' });
    expect(firstSwitch).not.toHaveAttribute('id');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders FilterSelect with accessible label and handles value changes', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    render(
      <FilterSelect label="按状态筛选" value="all" onChange={(e) => onChange(e.target.value)}>
        <option value="all">全部</option>
        <option value="enabled">仅启用</option>
      </FilterSelect>
    );

    const select = screen.getByRole('combobox', { name: '按状态筛选' });
    await user.selectOptions(select, 'enabled');
    expect(onChange).toHaveBeenCalledWith('enabled');
  });

  it('supports typing, conditional clear button, default clear, and custom onClear in SearchField', async () => {
    const user = userEvent.setup();
    const onClear = vi.fn();

    function SearchHarness() {
      const [query, setQuery] = useState('');
      return (
        <SearchField
          value={query}
          onChange={setQuery}
          label="搜索任务"
          placeholder="输入任务名"
          clearLabel="清除关键词"
          onClear={() => {
            onClear();
            setQuery('');
          }}
        />
      );
    }

    render(<SearchHarness />);

    const input = screen.getByRole('textbox', { name: '搜索任务' });
    expect(screen.queryByRole('button', { name: '清除关键词' })).not.toBeInTheDocument();

    await user.type(input, 'anime');
    expect(input).toHaveValue('anime');

    await user.click(screen.getByRole('button', { name: '清除关键词' }));
    expect(onClear).toHaveBeenCalledTimes(1);
    expect(input).toHaveValue('');
  });

  it('toggles Switch and combines FormRow label with local label when inside non-group FormRow', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    render(
      <FormRow label="防误删熔断" extra="超过阈值时进入人工审批">
        <Switch checked={false} onChange={onChange} label="启用熔断保护" />
      </FormRow>
    );

    const sw = screen.getByRole('switch', { name: '防误删熔断 启用熔断保护' });
    expect(sw).toHaveAttribute('aria-checked', 'false');
    expect(sw).toHaveAccessibleDescription('超过阈值时进入人工审批');

    await user.click(sw);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it('wires FormRow error with role=alert, aria-invalid, merged aria-describedby, and error border across controls', async () => {
    const { container } = render(
      <form>
        <FormRow label="站点地址" required extra="包含协议前缀" error="请输入合法的 URL">
          <FieldInput defaultValue="invalid" />
        </FormRow>
        <FormRow label="日志级别" extra="调整日志输出" error="请选择有效级别">
          <FieldSelect defaultValue="info">
            <option value="info">INFO</option>
          </FieldSelect>
        </FormRow>
        <FormRow label="排除关键词" extra="每行一个" error="关键词格式错误">
          <FieldTextarea defaultValue="bad[" />
        </FormRow>
        <FormRow label="启用保护" extra="防止误删" error="必须开启保护">
          <Switch checked={false} onChange={vi.fn()} label="开启" />
        </FormRow>
        <FormRow label="通知事件" group required extra="可多选" error="至少选择一项">
          <Switch checked={false} onChange={vi.fn()} label="同步完成" />
        </FormRow>
      </form>
    );

    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(5);
    expect(alerts[0]).toHaveTextContent('请输入合法的 URL');

    const urlInput = screen.getByLabelText(/^站点地址/);
    expect(urlInput).toHaveAttribute('aria-invalid', 'true');
    expect(urlInput).toHaveAccessibleDescription('请输入合法的 URL 包含协议前缀');
    expect(urlInput.className).toContain('!border-red-500');

    const levelSelect = screen.getByLabelText('日志级别');
    expect(levelSelect).toHaveAttribute('aria-invalid', 'true');
    expect(levelSelect).toHaveAccessibleDescription('请选择有效级别 调整日志输出');
    expect(levelSelect.className).toContain('!border-red-500');

    const keywordsArea = screen.getByLabelText('排除关键词');
    expect(keywordsArea).toHaveAttribute('aria-invalid', 'true');
    expect(keywordsArea).toHaveAccessibleDescription('关键词格式错误 每行一个');
    expect(keywordsArea.className).toContain('!border-red-500');

    const sw = screen.getByRole('switch', { name: '启用保护 开启' });
    expect(sw).toHaveAttribute('aria-invalid', 'true');
    expect(sw).toHaveAccessibleDescription('必须开启保护 防止误删');

    const group = screen.getByRole('group', { name: '通知事件（必填）' });
    expect(group).toHaveAccessibleDescription('至少选择一项 可多选');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
