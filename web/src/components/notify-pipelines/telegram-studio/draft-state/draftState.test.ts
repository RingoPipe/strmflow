import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TelegramConfig } from '../../types';
import { useTelegramStudioDraftState } from '../useTelegramStudioDraftState';
import {
  createInitialDraftState,
  createReopenedDraftState,
  getCurrentDraftSnapshot,
  isDraftStateDirty,
  resolveDefaultScenarioKey,
  resolveInitialViewMode,
  resolvePosterStyle,
} from './draftStateDefaults';
import { resolveSetStateAction, telegramStudioDraftReducer } from './draftStateReducer';
import { createDraftStateSetters } from './draftStateSetters';
import type { UseTelegramStudioDraftStateParams } from './types';

const baseConfig: TelegramConfig = {
  enabled: true,
  bot_token: '123:abc',
  chat_id: '-1001',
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
  emby_poster_style: 'backdrop',
};

const defaultButtons = [[{ text: '打开', url: '{{emby_url}}', style: '' }]];

function makeParams(
  overrides: Partial<UseTelegramStudioDraftStateParams> = {}
): UseTelegramStudioDraftStateParams {
  return {
    open: true,
    event: 'emby_event',
    eventLabel: 'Emby 通知',
    initialTab: 'standard',
    telegramConfig: baseConfig,
    editingTemplate: null,
    startBlank: false,
    defaultStd: 'default-std',
    defaultRich: 'default-rich',
    defaultButtons,
    ...overrides,
  };
}

describe('draftStateDefaults', () => {
  it('resolves poster style, default scenario key, and initial view mode', () => {
    expect(resolvePosterStyle('poster')).toBe('poster');
    expect(resolvePosterStyle('backdrop')).toBe('backdrop');
    expect(resolvePosterStyle(undefined)).toBe('backdrop');

    expect(resolveDefaultScenarioKey('emby_event')).toBeTruthy();
    expect(resolveInitialViewMode(true)).toBe('code');
    expect(resolveInitialViewMode(false)).toBe('split');
  });

  it('creates initial and reopened states while preserving viewMode on reopen', () => {
    const initial = createInitialDraftState(makeParams(), false);
    expect(initial.viewMode).toBe('split');
    expect(initial.stdDraft).toBe('default-std');
    expect(initial.activeTab).toBe('standard');

    const modified = {
      ...initial,
      viewMode: 'preview' as const,
      stdDraft: 'edited-std',
      showVarMenu: true,
      showSyntaxHelp: true,
    };

    const reopened = createReopenedDraftState(
      modified,
      makeParams({ initialTab: 'rich', startBlank: true })
    );
    expect(reopened.viewMode).toBe('preview');
    expect(reopened.activeTab).toBe('rich');
    expect(reopened.lastCodeTab).toBe('rich');
    expect(reopened.showVarMenu).toBe(false);
    expect(reopened.showSyntaxHelp).toBe(false);
    expect(reopened.showSaveAsBar).toBe(true);
  });

  it('computes dirty state from current and baseline snapshots', () => {
    const initial = createInitialDraftState(makeParams(), false);
    const snap = getCurrentDraftSnapshot(initial);
    expect(isDraftStateDirty(true, snap, initial.baselineSnapshot)).toBe(false);
    expect(
      isDraftStateDirty(false, { ...snap, stdDraft: 'changed' }, initial.baselineSnapshot)
    ).toBe(false);
    expect(
      isDraftStateDirty(true, { ...snap, stdDraft: 'changed' }, initial.baselineSnapshot)
    ).toBe(true);
  });
});

describe('telegramStudioDraftReducer', () => {
  it('supports direct and functional set_field updates with no-op identity preservation', () => {
    expect(resolveSetStateAction(false, true)).toBe(true);
    expect(resolveSetStateAction(false, (prev) => !prev)).toBe(true);

    const initial = createInitialDraftState(makeParams(), false);
    expect(
      telegramStudioDraftReducer(initial, {
        type: 'set_field',
        field: 'stdDraft',
        value: 'default-std',
      })
    ).toBe(initial);

    const toggled = telegramStudioDraftReducer(initial, {
      type: 'set_field',
      field: 'showSyntaxHelp',
      value: (prev) => !prev,
    });
    expect(toggled.showSyntaxHelp).toBe(true);
  });

  it('handles tab selection, poster style, mark_clean, and inline button mutations', () => {
    let state = createInitialDraftState(makeParams(), false);

    state = telegramStudioDraftReducer(state, { type: 'select_tab', tab: 'rich' });
    expect(state.activeTab).toBe('rich');
    expect(state.lastCodeTab).toBe('rich');

    state = telegramStudioDraftReducer(state, { type: 'select_tab', tab: 'buttons' });
    expect(state.activeTab).toBe('buttons');
    expect(state.lastCodeTab).toBe('rich');

    expect(
      telegramStudioDraftReducer(state, { type: 'set_poster_style', posterStyle: 'backdrop' })
    ).toBe(state);
    state = telegramStudioDraftReducer(state, { type: 'set_poster_style', posterStyle: 'poster' });
    expect(state.posterStyleDraft).toBe('poster');

    state = telegramStudioDraftReducer(state, { type: 'add_button_row', event: 'emby_event' });
    expect(state.buttonsDraft).toHaveLength(2);

    state = telegramStudioDraftReducer(state, { type: 'add_button_in_row', rowIdx: 0 });
    expect(state.buttonsDraft[0]).toHaveLength(2);

    state = telegramStudioDraftReducer(state, {
      type: 'update_button_field',
      rowIdx: 0,
      btnIdx: 1,
      patch: { text: '详情' },
    });
    expect(state.buttonsDraft[0][1].text).toBe('详情');

    state = telegramStudioDraftReducer(state, { type: 'remove_button', rowIdx: 0, btnIdx: 1 });
    expect(state.buttonsDraft[0]).toHaveLength(1);

    state = telegramStudioDraftReducer(state, { type: 'remove_button_row', rowIdx: 1 });
    expect(state.buttonsDraft).toHaveLength(1);

    state = telegramStudioDraftReducer(state, {
      type: 'set_field',
      field: 'templateName',
      value: 'My Template',
    });
    expect(isDraftStateDirty(true, getCurrentDraftSnapshot(state), state.baselineSnapshot)).toBe(
      true
    );

    state = telegramStudioDraftReducer(state, { type: 'mark_clean' });
    expect(isDraftStateDirty(true, getCurrentDraftSnapshot(state), state.baselineSnapshot)).toBe(
      false
    );
  });
});

describe('useTelegramStudioDraftState', () => {
  const originalMatchMedia = window.matchMedia;

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
  });

  it('wires state, dirty tracking, poster switch, compact view fallback, and button actions', () => {
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(max-width: 1023px)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    const onPosterStyleChange = vi.fn();
    const { result, rerender } = renderHook(
      (props: UseTelegramStudioDraftStateParams) => useTelegramStudioDraftState(props),
      { initialProps: makeParams({ onPosterStyleChange }) }
    );

    expect(result.current.viewMode).toBe('code');
    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.setViewMode('split');
    });
    expect(result.current.viewMode).toBe('code');

    act(() => {
      result.current.setCurrentCode('updated-std');
      result.current.handleSelectTab('rich');
    });
    expect(result.current.stdDraft).toBe('updated-std');
    expect(result.current.previewCodeTab).toBe('rich');
    expect(result.current.isDirty).toBe(true);

    act(() => {
      result.current.setCurrentCode('updated-rich');
      result.current.handlePosterStyleSwitch('poster');
      result.current.addButtonRow();
      result.current.addButtonInRow(0);
      result.current.updateButtonField(0, 1, { text: '测试' });
      result.current.removeButton(0, 1);
      result.current.removeButtonRow(1);
    });
    expect(result.current.richDraft).toBe('updated-rich');
    expect(result.current.posterStyleDraft).toBe('poster');
    expect(onPosterStyleChange).toHaveBeenCalledWith('poster');

    act(() => {
      result.current.markClean();
    });
    expect(result.current.isDirty).toBe(false);

    rerender(
      makeParams({
        onPosterStyleChange,
        telegramConfig: { ...baseConfig, emby_poster_style: 'poster' },
      })
    );
    expect(result.current.richDraft).toBe('updated-rich');
  });

  it('preserves referential stability for setCurrentCode, addButtonRow, and setters across re-renders', () => {
    const initialParams = makeParams();
    const { result, rerender } = renderHook(
      (props: UseTelegramStudioDraftStateParams) => useTelegramStudioDraftState(props),
      { initialProps: initialParams }
    );

    const firstSetCurrentCode = result.current.setCurrentCode;
    const firstAddButtonRow = result.current.addButtonRow;
    const firstSetViewMode = result.current.setViewMode;

    act(() => {
      result.current.setTemplateName('Renamed');
    });

    expect(result.current.setCurrentCode).toBe(firstSetCurrentCode);
    expect(result.current.addButtonRow).toBe(firstAddButtonRow);
    expect(result.current.setViewMode).toBe(firstSetViewMode);

    rerender(makeParams({ event: 'sync_task' }));
    expect(result.current.setCurrentCode).toBe(firstSetCurrentCode);
    expect(result.current.setViewMode).toBe(firstSetViewMode);
    expect(result.current.addButtonRow).not.toBe(firstAddButtonRow);
  });

  it('dispatches all expected actions from createDraftStateSetters', () => {
    const dispatch = vi.fn();
    const setters = createDraftStateSetters(dispatch);

    setters.setActiveTab('rich');
    setters.setLastCodeTab('standard');
    setters.setViewMode('preview');
    setters.setScenarioKey('batch');
    setters.setStdDraft('s');
    setters.setRichDraft('r');
    setters.setButtonsDraft([]);
    setters.setTemplateName('tpl');
    setters.setShowSaveAsBar(true);
    setters.setDetachedNew(true);
    setters.setShowVarMenu(true);
    setters.setShowSyntaxHelp(true);
    setters.markClean();
    setters.handleSelectTab('buttons');
    setters.addButtonInRow(0);
    setters.updateButtonField(0, 0, { text: 'OK' });
    setters.removeButton(0, 0);
    setters.removeButtonRow(0);
    setters.addButtonRowForEvent('sync_task');

    expect(dispatch).toHaveBeenCalledTimes(19);
    expect(dispatch).toHaveBeenCalledWith({
      type: 'set_field',
      field: 'templateName',
      value: 'tpl',
    });
    expect(dispatch).toHaveBeenCalledWith({ type: 'add_button_row', event: 'sync_task' });
  });
});
