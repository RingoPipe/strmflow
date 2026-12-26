import { createRef, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  Checkbox,
  FieldGroup,
  FieldInput,
  FieldSelect,
  FieldTextarea,
  FilterSelect,
  FormField,
  FormRow,
  SearchField,
  Switch,
} from './FormControls';
import { IconButton } from './IconButton';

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

  it('binds stacked FormField label, hint, required state, and tooltip to child controls', async () => {
    const inputRef = createRef<HTMLInputElement>();
    const selectRef = createRef<HTMLSelectElement>();
    const textareaRef = createRef<HTMLTextAreaElement>();

    const { container } = render(
      <form>
        <FormField label="剧集名称" required tip="用于批量重命名的前缀" extra="留空时保留原始名称">
          <FieldInput ref={inputRef} defaultValue="Frieren" />
        </FormField>
        <FormField label="处理策略" extra="选择冲突处理模式">
          <FieldSelect ref={selectRef} defaultValue="skip">
            <option value="skip">跳过</option>
            <option value="overwrite">覆盖</option>
          </FieldSelect>
        </FormField>
        <FormField label="备注说明">
          <FieldTextarea ref={textareaRef} defaultValue="test" />
        </FormField>
      </form>
    );

    const nameInput = screen.getByLabelText(/^剧集名称/, { selector: 'input' });
    expect(nameInput).toBe(inputRef.current);
    expect(nameInput).toHaveAttribute('aria-required', 'true');
    expect(nameInput).toHaveAccessibleDescription('留空时保留原始名称');
    expect(screen.getByRole('button', { name: '剧集名称说明' })).toBeInTheDocument();

    const policySelect = screen.getByLabelText('处理策略');
    expect(policySelect).toBe(selectRef.current);
    expect(policySelect).toHaveAccessibleDescription('选择冲突处理模式');

    const noteArea = screen.getByLabelText('备注说明');
    expect(noteArea).toBe(textareaRef.current);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders FieldGroup with semantic fieldset/legend and isolates child control ids', async () => {
    const { container } = render(
      <FieldGroup legend="删除范围" extra="此操作不可撤销">
        <label>
          <input type="radio" name="scope" defaultChecked />
          仅删除号池
        </label>
        <label>
          <input type="radio" name="scope" />
          同时删除本地 SA
        </label>
      </FieldGroup>
    );

    const group = screen.getByRole('group', { name: '删除范围' });
    expect(group.tagName).toBe('FIELDSET');
    expect(group).toHaveAccessibleDescription('此操作不可撤销');

    const radios = screen.getAllByRole('radio');
    expect(radios).toHaveLength(2);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports Switch ariaLabelledBy and ariaDescribedBy and warns in dev when unnamed', async () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});

    const { container } = render(
      <div>
        <div>
          <span id="sw-title">启用 GCP SA 建号</span>
          <span id="sw-desc">用于批量创建服务账号并签发密钥</span>
          <Switch
            checked={false}
            onChange={vi.fn()}
            ariaLabelledBy="sw-title"
            ariaDescribedBy="sw-desc"
          />
        </div>
      </div>
    );

    const namedSwitch = screen.getByRole('switch', { name: '启用 GCP SA 建号' });
    expect(namedSwitch).toHaveAccessibleDescription('用于批量创建服务账号并签发密钥');
    expect(warnSpy).not.toHaveBeenCalled();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    render(<Switch checked={false} onChange={vi.fn()} />);
    expect(warnSpy).toHaveBeenCalledWith(
      expect.stringContaining('Switch rendered without an accessible name')
    );

    warnSpy.mockRestore();
  });

  it('renders IconButton with required aria-label, default title, and aria-hidden child icon', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    const btnRef = createRef<HTMLButtonElement>();

    const { container } = render(
      <div>
        <IconButton ref={btnRef} label="刷新运行记录" onClick={onClick}>
          <svg data-testid="refresh-svg" />
        </IconButton>
        <IconButton label="重置密钥" title="重置并生成新密钥">
          <svg data-testid="rotate-svg" />
        </IconButton>
      </div>
    );

    const refreshBtn = screen.getByRole('button', { name: '刷新运行记录' });
    expect(refreshBtn).toBe(btnRef.current);
    expect(refreshBtn).toHaveAttribute('title', '刷新运行记录');
    expect(screen.getByTestId('refresh-svg')).toHaveAttribute('aria-hidden', 'true');

    await user.click(refreshBtn);
    expect(onClick).toHaveBeenCalledTimes(1);

    const rotateBtn = screen.getByRole('button', { name: '重置密钥' });
    expect(rotateBtn).toHaveAttribute('title', '重置并生成新密钥');
    expect(screen.getByTestId('rotate-svg')).toHaveAttribute('aria-hidden', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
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

  it('wires FormField error with role=alert, aria-invalid, merged aria-describedby, and error border', async () => {
    const { container } = render(
      <form>
        <FormField label="任务名称" required extra="用于区分同步任务" error="请填写任务名称">
          <FieldInput defaultValue="" />
        </FormField>
        <FormField label="输出格式" extra="选择目标格式" error="请选择有效格式">
          <FieldSelect defaultValue="json">
            <option value="json">JSON</option>
          </FieldSelect>
        </FormField>
        <FormField label="自定义模板" extra="支持变量占位符" error="模板不能为空">
          <FieldTextarea defaultValue="" />
        </FormField>
      </form>
    );

    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(3);
    expect(alerts[0]).toHaveTextContent('请填写任务名称');

    const nameInput = screen.getByLabelText(/^任务名称/);
    expect(nameInput).toHaveAttribute('aria-invalid', 'true');
    expect(nameInput).toHaveAccessibleDescription('请填写任务名称 用于区分同步任务');
    expect(nameInput.className).toContain('!border-red-500');

    const formatSelect = screen.getByLabelText('输出格式');
    expect(formatSelect).toHaveAttribute('aria-invalid', 'true');
    expect(formatSelect).toHaveAccessibleDescription('请选择有效格式 选择目标格式');
    expect(formatSelect.className).toContain('!border-red-500');

    const templateArea = screen.getByLabelText('自定义模板');
    expect(templateArea).toHaveAttribute('aria-invalid', 'true');
    expect(templateArea).toHaveAccessibleDescription('模板不能为空 支持变量占位符');
    expect(templateArea.className).toContain('!border-red-500');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('preserves border-control-border and hover:border-control-border-hover on compact FilterSelect and SearchField', () => {
    render(
      <div>
        <FilterSelect
          label="紧凑筛选"
          size="compact"
          value="all"
          onChange={vi.fn()}
          className="w-28 text-ink-secondary"
        >
          <option value="all">全部</option>
        </FilterSelect>
        <SearchField
          value="query"
          onChange={vi.fn()}
          label="紧凑搜索"
          size="compact"
          className="w-full"
          inputClassName="font-mono"
        />
      </div>
    );

    const select = screen.getByRole('combobox', { name: '紧凑筛选' });
    expect(select).toHaveClass(
      'border-control-border',
      'hover:border-control-border-hover',
      'focus:border-ink-success',
      'h-11',
      'lg:h-7',
      'w-28',
      'text-ink-secondary'
    );
    expect(select.className).not.toContain('border-border-default');
    expect(select.className).not.toContain('hover:border-border-strong');

    const input = screen.getByRole('textbox', { name: '紧凑搜索' });
    expect(input).toHaveClass(
      'border-control-border',
      'hover:border-control-border-hover',
      'focus:border-ink-success',
      'h-11',
      'lg:h-7',
      'pl-7',
      'pr-11',
      'lg:pr-8',
      'font-mono'
    );
    expect(input.className).not.toContain('border-border-default');
    expect(input.className).not.toContain('hover:border-border-strong');
  });

  it('restores focus to SearchField input after clicking Clear and hides decorative clear icon', async () => {
    const user = userEvent.setup();

    function ClearFocusHarness() {
      const [query, setQuery] = useState('initial');
      return <SearchField value={query} onChange={setQuery} label="搜索规则" />;
    }

    render(<ClearFocusHarness />);
    const input = screen.getByRole('textbox', { name: '搜索规则' });
    const clearBtn = screen.getByRole('button', { name: '清空搜索' });
    expect(clearBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    await user.click(clearBtn);
    expect(input).toHaveValue('');
    expect(input).toHaveFocus();
  });

  it('binds Checkbox to FormField accessibility attributes and respects group isolation', async () => {
    const { container } = render(
      <div>
        <FormField label="同意条款" required extra="必须勾选后才能继续" error="请先勾选同意条款">
          <Checkbox />
        </FormField>
        <FormRow label="通知渠道" group extra="可多选">
          <Checkbox label="邮件" />
        </FormRow>
      </div>
    );

    const singleCheckbox = screen.getByLabelText(/^同意条款/);
    expect(singleCheckbox).toHaveAttribute('aria-required', 'true');
    expect(singleCheckbox).toHaveAttribute('aria-invalid', 'true');
    expect(singleCheckbox).toHaveAccessibleDescription('请先勾选同意条款 必须勾选后才能继续');

    const groupCheckbox = screen.getByRole('checkbox', { name: '邮件' });
    expect(groupCheckbox).not.toHaveAttribute('id');
    expect(groupCheckbox).not.toHaveAttribute('aria-required');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('wires aria-required onto Switch inside a required non-group FormField and omits it in group mode', () => {
    render(
      <div>
        <FormField label="启用自动同步" required>
          <Switch checked={false} onChange={vi.fn()} label="开启" />
        </FormField>
        <FormRow label="通知开关" group required>
          <Switch checked={false} onChange={vi.fn()} label="失败通知" />
        </FormRow>
      </div>
    );

    const singleSwitch = screen.getByRole('switch', { name: '启用自动同步 开启' });
    expect(singleSwitch).toHaveAttribute('aria-required', 'true');

    const groupSwitch = screen.getByRole('switch', { name: '失败通知' });
    expect(groupSwitch).not.toHaveAttribute('aria-required');
  });
});
