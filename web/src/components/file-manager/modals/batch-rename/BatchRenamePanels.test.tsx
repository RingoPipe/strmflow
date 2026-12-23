import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { BatchRenameRuleState } from '../useBatchRename';
import { BatchRenameAffixPanel } from './BatchRenameAffixPanel';
import { BatchRenameEpisodePanel } from './BatchRenameEpisodePanel';
import { BatchRenameReplacePanel } from './BatchRenameReplacePanel';
import { BatchRenameSequencePanel } from './BatchRenameSequencePanel';

function makeRuleState(overrides: Partial<BatchRenameRuleState> = {}): BatchRenameRuleState {
  return {
    mode: 'episode',
    find: '',
    replace: '',
    useRegex: false,
    caseSensitive: false,
    includeExt: false,
    prefix: '',
    suffix: '',
    trimStart: 0,
    trimEnd: 0,
    title: '',
    season: '1',
    epOffset: 0,
    epPad: 2,
    keepTags: true,
    episodeTpl: '{title} S{season}E{ep}{tags}{ext}',
    startNum: 1,
    step: 1,
    seqTpl: '{title} {num}{ext}',
    templateTokens: [],
    fieldOverrides: {},
    ...overrides,
  };
}

describe('BatchRename rule panels', () => {
  it('updates all fields in BatchRenameEpisodePanel', () => {
    const setRuleField = vi.fn();
    render(<BatchRenameEpisodePanel ruleState={makeRuleState()} setRuleField={setRuleField} />);

    fireEvent.change(screen.getByLabelText('剧名（留空自动提取）'), { target: { value: 'Show' } });
    fireEvent.change(screen.getByLabelText('季号 (S)'), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('集数偏移'), { target: { value: '12' } });
    fireEvent.change(screen.getByLabelText('补零位数'), { target: { value: '3' } });
    fireEvent.change(screen.getByLabelText(/输出模板/), {
      target: { value: '{title} E{ep}{ext}' },
    });
    fireEvent.click(screen.getByLabelText('保留尾部分辨率/字幕标签'));

    expect(setRuleField).toHaveBeenCalledWith('title', 'Show');
    expect(setRuleField).toHaveBeenCalledWith('season', '2');
    expect(setRuleField).toHaveBeenCalledWith('epOffset', 12);
    expect(setRuleField).toHaveBeenCalledWith('epPad', 3);
    expect(setRuleField).toHaveBeenCalledWith('episodeTpl', '{title} E{ep}{ext}');
    expect(setRuleField).toHaveBeenCalledWith('keepTags', false);
  });

  it('updates all fields in BatchRenameReplacePanel', () => {
    const setRuleField = vi.fn();
    render(<BatchRenameReplacePanel ruleState={makeRuleState()} setRuleField={setRuleField} />);

    fireEvent.change(screen.getByLabelText('查找内容'), { target: { value: 'old' } });
    fireEvent.change(screen.getByLabelText('替换为'), { target: { value: 'new' } });
    fireEvent.click(screen.getByLabelText('启用正则表达式'));
    fireEvent.click(screen.getByLabelText('区分大小写'));
    fireEvent.click(screen.getByLabelText('同时匹配扩展名'));

    expect(setRuleField).toHaveBeenCalledWith('find', 'old');
    expect(setRuleField).toHaveBeenCalledWith('replace', 'new');
    expect(setRuleField).toHaveBeenCalledWith('useRegex', true);
    expect(setRuleField).toHaveBeenCalledWith('caseSensitive', true);
    expect(setRuleField).toHaveBeenCalledWith('includeExt', true);
  });

  it('updates all fields in BatchRenameAffixPanel', () => {
    const setRuleField = vi.fn();
    render(<BatchRenameAffixPanel ruleState={makeRuleState()} setRuleField={setRuleField} />);

    fireEvent.change(screen.getByLabelText('添加前缀'), { target: { value: 'PRE_' } });
    fireEvent.change(screen.getByLabelText('添加后缀（扩展名前）'), { target: { value: '_SUF' } });
    fireEvent.change(screen.getByLabelText('裁去开头字符数'), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('裁去末尾字符数'), { target: { value: '3' } });

    expect(setRuleField).toHaveBeenCalledWith('prefix', 'PRE_');
    expect(setRuleField).toHaveBeenCalledWith('suffix', '_SUF');
    expect(setRuleField).toHaveBeenCalledWith('trimStart', 2);
    expect(setRuleField).toHaveBeenCalledWith('trimEnd', 3);
  });

  it('updates all fields in BatchRenameSequencePanel', () => {
    const setRuleField = vi.fn();
    render(<BatchRenameSequencePanel ruleState={makeRuleState()} setRuleField={setRuleField} />);

    fireEvent.change(screen.getByLabelText('名称前缀 ({title})'), { target: { value: 'Clip' } });
    fireEvent.change(screen.getByLabelText('起始序号'), { target: { value: '10' } });
    fireEvent.change(screen.getByLabelText('步长'), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('补零'), { target: { value: '4' } });
    fireEvent.change(screen.getByLabelText('模板'), { target: { value: '{title}_{num}{ext}' } });

    expect(setRuleField).toHaveBeenCalledWith('title', 'Clip');
    expect(setRuleField).toHaveBeenCalledWith('startNum', 10);
    expect(setRuleField).toHaveBeenCalledWith('step', 2);
    expect(setRuleField).toHaveBeenCalledWith('epPad', 4);
    expect(setRuleField).toHaveBeenCalledWith('seqTpl', '{title}_{num}{ext}');
  });
});
