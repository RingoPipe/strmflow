import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { TelegramScenarioSpec } from '../telegramTemplateHelpers';
import { StudioModeBar, StudioPreviewPane, StudioSaveAsBar } from './StudioPreviewPane';

const SCENARIOS: TelegramScenarioSpec[] = [
  {
    key: 'movie',
    label: '电影入库',
    sampleVars: { title: 'Inception', header_name: '盗梦空间' },
  },
  {
    key: 'episode',
    label: '剧集更新',
    sampleVars: { title: 'Severance S02E01' },
  },
];

describe('StudioModeBar', () => {
  it('renders tabs, customized indicators, button counts, and invokes callbacks', async () => {
    const user = userEvent.setup();
    const onSelectTab = vi.fn();
    const onStartBlank = vi.fn();
    const onTranspile = vi.fn();
    const onToggleSyntaxHelp = vi.fn();

    render(
      <StudioModeBar
        studioTabsId="studio-tabs"
        syntaxHelpId="syntax-help"
        activeTab="standard"
        stdCustomized={true}
        richCustomized={false}
        buttonsCustomized={true}
        totalButtonsCount={3}
        canSaveAsTemplate={true}
        transpiling={false}
        showSyntaxHelp={false}
        onSelectTab={onSelectTab}
        onStartBlank={onStartBlank}
        onTranspile={onTranspile}
        onToggleSyntaxHelp={onToggleSyntaxHelp}
      />
    );

    expect(screen.getByTestId('studio-tab-customized-standard')).toBeInTheDocument();
    expect(screen.queryByTestId('studio-tab-customized-rich')).not.toBeInTheDocument();
    expect(screen.getByTestId('studio-tab-customized-buttons')).toBeInTheDocument();
    expect(screen.getByText('(3)')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: /Rich Message/ }));
    expect(onSelectTab).toHaveBeenCalledWith('rich');

    await user.click(screen.getByRole('button', { name: /新建空白/ }));
    expect(onStartBlank).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /按普通模板重新转译/ }));
    expect(onTranspile).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /语法说明/ }));
    expect(onToggleSyntaxHelp).toHaveBeenCalledTimes(1);
  });
});

describe('StudioPreviewPane', () => {
  it('switches scenarios and renders preview mode label for rich and standard modes', async () => {
    const user = userEvent.setup();
    const onSelectScenario = vi.fn();
    const onPosterStyleSwitch = vi.fn();

    const { rerender } = render(
      <StudioPreviewPane
        event="emby_event"
        viewMode="split"
        previewCodeTab="rich"
        scenarios={SCENARIOS}
        activeScenario={SCENARIOS[0]}
        livePreviewHtml="<b>盗梦空间</b>"
        showEmbyButtons={true}
        previewButtons={[]}
        posterStyleDraft="poster"
        onSelectScenario={onSelectScenario}
        onPosterStyleSwitch={onPosterStyleSwitch}
      />
    );

    expect(screen.getByText('Telegram Rich 预览')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '剧集更新' }));
    expect(onSelectScenario).toHaveBeenCalledWith('episode');

    rerender(
      <StudioPreviewPane
        event="sync_task"
        viewMode="preview"
        previewCodeTab="standard"
        scenarios={SCENARIOS}
        activeScenario={SCENARIOS[1]}
        livePreviewHtml="<b>同步完成</b>"
        showEmbyButtons={false}
        previewButtons={[]}
        posterStyleDraft="backdrop"
        onSelectScenario={onSelectScenario}
        onPosterStyleSwitch={onPosterStyleSwitch}
      />
    );

    expect(screen.getByText('普通消息 HTML 预览')).toBeInTheDocument();
  });
});

describe('StudioSaveAsBar', () => {
  it('updates template name and switches CTA label between create and edit modes', async () => {
    const user = userEvent.setup();
    const onNameChange = vi.fn();
    const onSaveNamed = vi.fn();

    const { rerender } = render(
      <StudioSaveAsBar
        templateName=""
        isEditing={false}
        disabled={false}
        onNameChange={onNameChange}
        onSaveNamed={onSaveNamed}
      />
    );

    const input = screen.getByRole('textbox', { name: '自定义模板名称' });
    await user.type(input, 'A');
    expect(onNameChange).toHaveBeenCalledWith('A');

    await user.click(screen.getByRole('button', { name: '保存为我的模板并应用' }));
    expect(onSaveNamed).toHaveBeenCalledTimes(1);

    rerender(
      <StudioSaveAsBar
        templateName="追番画报"
        isEditing={true}
        disabled={true}
        onNameChange={onNameChange}
        onSaveNamed={onSaveNamed}
      />
    );

    const updateBtn = screen.getByRole('button', { name: '更新并应用此模板' });
    expect(updateBtn).toBeDisabled();
  });
});
