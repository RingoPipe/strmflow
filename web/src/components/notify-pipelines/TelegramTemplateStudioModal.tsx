import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Code2,
  Columns2,
  Eye,
  FilePlus2,
  FolderPlus,
  HelpCircle,
  Plus,
  RefreshCw,
  RotateCcw,
  Send,
  Trash2,
} from 'lucide-react';
import {
  integrationsApi,
  type TelegramTemplateDiagnostic,
  type TelegramTemplateValidationResult,
} from '../../api/integrations';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../types';
import { useMediaQuery } from '../../hooks/useMediaQuery';
import {
  DisclosureButton,
  PopoverMenu,
  PopoverMenuItem,
  ToggleButton,
  ToggleButtonGroup,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';
import { Modal } from '../ui/Modal';
import { highlightTelegramTemplate } from './telegramCodeHighlight';
import { TelegramRichPreview, type TelegramPosterStyle } from './TelegramRichPreview';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_TEMPLATE_EVENTS,
  cloneInlineButtonRows,
  getBlankTemplate,
  getDefaultInlineButtons,
  getPresetTemplate,
  inlineButtonsEqual,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
  type TelegramTemplateEventKey,
} from './telegramTemplateHelpers';
import type { NotifyToastFn, TelegramConfig } from './types';

type StudioTab = 'standard' | 'rich' | 'buttons';
type StudioViewMode = 'code' | 'split' | 'preview';

const BUTTON_STYLE_OPTIONS: Array<{ value: string; label: string }> = [
  { value: '', label: '默认' },
  { value: 'primary', label: '主色蓝' },
  { value: 'success', label: '成功绿' },
  { value: 'danger', label: '警示红' },
];

interface ToolbarAction {
  key: string;
  label: string;
  title: string;
  wrap?: [string, string];
  insert?: string;
  richOnly?: boolean;
}

const TOOLBAR_ACTIONS: ToolbarAction[] = [
  { key: 'b', label: 'B', title: '加粗 <b>...</b>', wrap: ['<b>', '</b>'] },
  { key: 'i', label: 'I', title: '斜体 <i>...</i>', wrap: ['<i>', '</i>'] },
  { key: 'u', label: 'U', title: '下划线 <u>...</u>', wrap: ['<u>', '</u>'] },
  { key: 's', label: 'S', title: '删除线 <s>...</s>', wrap: ['<s>', '</s>'] },
  { key: 'code', label: '<>', title: '行内代码 <code>...</code>', wrap: ['<code>', '</code>'] },
  {
    key: 'mark',
    label: '亮',
    title: '荧光高亮 <mark>...</mark>',
    wrap: ['<mark>', '</mark>'],
    richOnly: true,
  },
  {
    key: 'spoiler',
    label: '隐',
    title: '防剧透遮罩 <tg-spoiler>...</tg-spoiler>',
    wrap: ['<tg-spoiler>', '</tg-spoiler>'],
  },
  {
    key: 'a',
    label: '🔗',
    title: '超链接 <a href="...">...</a>',
    wrap: ['<a href="https://example.com">', '</a>'],
  },
  {
    key: 'h3',
    label: 'H3',
    title: '标题 <h3>...</h3>（任意 Telegram 标题级均可使用）',
    wrap: ['<h3>', '</h3>'],
    richOnly: true,
  },
  { key: 'p', label: 'P', title: '段落 <p>...</p>', wrap: ['<p>', '</p>'], richOnly: true },
  { key: 'br', label: '↵', title: '换行 <br>', insert: '<br>', richOnly: true },
  { key: 'hr', label: '—', title: '分隔线 <hr/>', insert: '\n<hr/>\n', richOnly: true },
  {
    key: 'quote',
    label: '❝',
    title: '引用块 <blockquote expandable>...</blockquote>',
    wrap: ['<blockquote expandable>', '</blockquote>'],
  },
  {
    key: 'table',
    label: '⊞',
    title: '紧凑双列表格 <table bordered striped compact>（可自由扩展列数）',
    insert:
      '\n<table bordered striped compact>\n<tr><td>⚙️\u00A0字段1</td><td><b>值1</b></td></tr>\n<tr><td>🎞️\u00A0字段2</td><td><code>值2</code></td></tr>\n</table>\n',
    richOnly: true,
  },
  {
    key: 'details',
    label: '⌄',
    title: '可折叠明细 <details><summary>...</summary>...</details>',
    insert: '\n<details><summary>📁 展开详情</summary>\n<p>明细内容</p>\n</details>\n',
    richOnly: true,
  },
  {
    key: 'diff',
    label: '±',
    title: 'Diff 语法高亮代码块',
    insert: '\n<pre><code class="language-diff">+ 新增项\n- 删除项</code></pre>\n',
  },
  {
    key: 'time',
    label: '🕒',
    title: '本地时区时间 <tg-time>',
    insert: '{{timestamp_html}}',
  },
  {
    key: 'btn',
    label: '🔘',
    title: '内置按钮行 <tg-button-row>',
    insert:
      '\n<tg-button-row><tg-button type="url" style="primary" url="https://example.com">打开链接</tg-button></tg-button-row>\n',
    richOnly: true,
  },
  {
    key: 'if',
    label: 'if',
    title: '条件渲染块 {{#if var}}...{{else}}...{{/if}}',
    wrap: ['{{#if rating}}', '{{else}}-{{/if}}'],
  },
];

export function TelegramTemplateStudioModal({
  open,
  event,
  initialTab,
  telegramConfig,
  editingTemplate,
  startBlank = false,
  onPosterStyleChange,
  onApply,
  onSaveAsTemplate,
  onClose,
  notify,
}: {
  open: boolean;
  event: TelegramTemplateEventKey;
  initialTab: 'standard' | 'rich';
  telegramConfig: TelegramConfig;
  editingTemplate?: TelegramSavedTemplate | null;
  startBlank?: boolean;
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
  onApply: (next: {
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => void;
  onSaveAsTemplate?: (next: {
    id?: string;
    name: string;
    event: TelegramTemplateEventKey;
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => void;
  onClose: () => void;
  notify?: NotifyToastFn;
}) {
  const preset = telegramConfig.template_preset || 'compact';
  const eventMeta =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === event) ?? TELEGRAM_TEMPLATE_EVENTS[0];
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const variables = TELEGRAM_EVENT_VARIABLES[event];

  const defaultStd = useMemo(() => getPresetTemplate(preset, event, 'standard'), [preset, event]);
  const defaultRich = useMemo(() => getPresetTemplate(preset, event, 'rich'), [preset, event]);
  const defaultButtons = useMemo(() => getDefaultInlineButtons(event), [event]);

  const savedStd = telegramConfig.custom_templates?.[event] ?? '';
  const savedRich = telegramConfig.custom_rich_templates?.[event] ?? '';

  const isCompactStudio = useMediaQuery('(max-width: 1023px)');
  const [activeTab, setActiveTab] = useState<StudioTab>(initialTab);
  const [lastCodeTab, setLastCodeTab] = useState<'standard' | 'rich'>(initialTab);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    isCompactStudio ? 'code' : 'split'
  );
  const [scenarioKey, setScenarioKey] = useState<string>(scenarios[0]?.key ?? 'single');
  const [stdDraft, setStdDraft] = useState<string>(savedStd || defaultStd);
  const [richDraft, setRichDraft] = useState<string>(savedRich || defaultRich);
  const [buttonsDraft, setButtonsDraft] = useState<TelegramInlineButtonTemplate[][]>(() =>
    cloneInlineButtonRows(telegramConfig.custom_inline_buttons?.[event] ?? defaultButtons)
  );
  const [posterStyleDraft, setPosterStyleDraft] = useState<TelegramPosterStyle>(
    telegramConfig.emby_poster_style === 'poster' ? 'poster' : 'backdrop'
  );
  const [templateName, setTemplateName] = useState<string>(editingTemplate?.name ?? '');
  const [showSaveAsBar, setShowSaveAsBar] = useState(false);
  const [detachedNew, setDetachedNew] = useState(false);
  const [showVarMenu, setShowVarMenu] = useState(false);
  const [varMenuContainer, setVarMenuContainer] = useState<HTMLDivElement | null>(null);
  const [showSyntaxHelp, setShowSyntaxHelp] = useState(false);
  const [transpiling, setTranspiling] = useState(false);
  const [testingScenario, setTestingScenario] = useState('');
  const [validating, setValidating] = useState(false);
  const [validationError, setValidationError] = useState('');
  const [validation, setValidation] = useState<TelegramTemplateValidationResult | null>(null);

  const studioTabsId = useId();
  const syntaxHelpId = useId();
  const editorRef = useRef<HTMLTextAreaElement | null>(null);
  const restoreEditorFocusRef = useRef(false);
  const highlightRef = useRef<HTMLPreElement | null>(null);
  const gutterRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setPosterStyleDraft(telegramConfig.emby_poster_style === 'poster' ? 'poster' : 'backdrop');
  }, [telegramConfig.emby_poster_style]);

  useEffect(() => {
    if (!open) return;
    if (isCompactStudio && viewMode === 'split') {
      setViewMode('code');
    }
  }, [isCompactStudio, open, viewMode]);

  useEffect(() => {
    if (!open) return;
    setActiveTab(initialTab);
    setLastCodeTab(initialTab);
    setDetachedNew(false);
    setScenarioKey(TELEGRAM_EVENT_SCENARIOS[event][0]?.key ?? 'single');
    if (editingTemplate) {
      setStdDraft(editingTemplate.standard_template || defaultStd);
      setRichDraft(editingTemplate.rich_html || defaultRich);
      setButtonsDraft(cloneInlineButtonRows(editingTemplate.inline_buttons ?? defaultButtons));
      setTemplateName(editingTemplate.name);
      setShowSaveAsBar(true);
    } else if (startBlank) {
      setStdDraft(getBlankTemplate(event, 'standard'));
      setRichDraft(getBlankTemplate(event, 'rich'));
      setButtonsDraft(cloneInlineButtonRows(defaultButtons));
      setTemplateName(`${eventMeta.label} · 自定义模板`);
      setShowSaveAsBar(true);
    } else {
      setStdDraft((telegramConfig.custom_templates?.[event] ?? '').trim() || defaultStd);
      setRichDraft((telegramConfig.custom_rich_templates?.[event] ?? '').trim() || defaultRich);
      setButtonsDraft(
        cloneInlineButtonRows(telegramConfig.custom_inline_buttons?.[event] ?? defaultButtons)
      );
      setTemplateName('');
      setShowSaveAsBar(false);
    }
    setShowVarMenu(false);
    setShowSyntaxHelp(false);
  }, [
    open,
    event,
    eventMeta.label,
    initialTab,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    telegramConfig.custom_templates,
    telegramConfig.custom_rich_templates,
    telegramConfig.custom_inline_buttons,
  ]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setValidating(true);
    setValidationError('');
    const timer = window.setTimeout(async () => {
      try {
        const res = await integrationsApi.validateTelegramTemplate({
          event,
          preset,
          standard_template: stdDraft,
          rich_html: richDraft,
        });
        if (!cancelled) {
          setValidation(res);
          setValidationError('');
        }
      } catch (err) {
        if (!cancelled) {
          setValidation(null);
          setValidationError(err instanceof Error ? err.message : '模板校验请求失败，请稍后重试');
        }
      } finally {
        if (!cancelled) setValidating(false);
      }
    }, 280);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, event, preset, stdDraft, richDraft]);

  const previewCodeTab: 'standard' | 'rich' = activeTab === 'buttons' ? lastCodeTab : activeTab;
  const currentCode = previewCodeTab === 'rich' ? richDraft : stdDraft;
  const setCurrentCode = useCallback(
    (next: string) => {
      if (previewCodeTab === 'rich') {
        setRichDraft(next);
      } else {
        setStdDraft(next);
      }
    },
    [previewCodeTab]
  );

  const handleSelectTab = (tab: StudioTab) => {
    setActiveTab(tab);
    if (tab === 'standard' || tab === 'rich') {
      setLastCodeTab(tab);
    }
  };

  const handlePosterStyleSwitch = (next: TelegramPosterStyle) => {
    setPosterStyleDraft(next);
    onPosterStyleChange?.(next);
  };

  const sanitizeButtonsDraft = (
    rows: TelegramInlineButtonTemplate[][]
  ): TelegramInlineButtonTemplate[][] =>
    rows
      .map((row) =>
        row
          .map((btn) => ({
            text: btn.text.trim(),
            url: btn.url.trim(),
            style: (btn.style ?? '').trim(),
          }))
          .filter((btn) => btn.text.length > 0 && btn.url.length > 0)
      )
      .filter((row) => row.length > 0);

  const addButtonRow = () => {
    if (buttonsDraft.length >= 8) return;
    setButtonsDraft((prev) => [
      ...prev,
      [
        {
          text: '🔗 打开链接',
          url: event === 'emby_event' ? '{{emby_url}}' : 'https://',
          style: '',
        },
      ],
    ]);
  };

  const addButtonInRow = (rowIdx: number) => {
    setButtonsDraft((prev) =>
      prev.map((row, idx) =>
        idx === rowIdx && row.length < 4
          ? [...row, { text: '新按钮', url: 'https://', style: '' }]
          : row
      )
    );
  };

  const updateButtonField = (
    rowIdx: number,
    btnIdx: number,
    patch: Partial<TelegramInlineButtonTemplate>
  ) => {
    setButtonsDraft((prev) =>
      prev.map((row, r) =>
        r === rowIdx ? row.map((btn, b) => (b === btnIdx ? { ...btn, ...patch } : btn)) : row
      )
    );
  };

  const removeButton = (rowIdx: number, btnIdx: number) => {
    setButtonsDraft((prev) =>
      prev
        .map((row, r) => (r === rowIdx ? row.filter((_, b) => b !== btnIdx) : row))
        .filter((row) => row.length > 0)
    );
  };

  const removeButtonRow = (rowIdx: number) => {
    setButtonsDraft((prev) => prev.filter((_, r) => r !== rowIdx));
  };

  const lineCount = useMemo(() => Math.max(12, currentCode.split('\n').length), [currentCode]);

  const groupedVariables = useMemo(() => {
    const groups = new Map<string, typeof variables>();
    for (const v of variables) {
      const list = groups.get(v.group) ?? [];
      list.push(v);
      groups.set(v.group, list);
    }
    return [...groups.entries()];
  }, [variables]);

  const activeScenario = useMemo(
    () => scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0],
    [scenarios, scenarioKey]
  );

  const livePreviewHtml = useMemo(() => {
    const remotePreview = validation?.previews.find((p) => p.scenario === activeScenario.key);
    if (remotePreview) {
      return previewCodeTab === 'rich' ? remotePreview.rich_html : remotePreview.standard_html;
    }
    return renderTelegramTemplatePreview(currentCode, event, activeScenario.key);
  }, [validation, activeScenario, previewCodeTab, currentCode, event]);

  const activeErrors = useMemo<TelegramTemplateDiagnostic[]>(() => {
    if (!validation) return [];
    return activeTab === 'rich' ? validation.rich_errors : validation.standard_errors;
  }, [validation, activeTab]);

  const activeWarnings = useMemo<TelegramTemplateDiagnostic[]>(() => {
    if (!validation) return [];
    return validation.warnings.filter((w) => !w.target || w.target === activeTab);
  }, [validation, activeTab]);

  const applyEditAtCursor = (action: { wrap?: [string, string]; insert?: string }) => {
    const el = editorRef.current;
    const text = currentCode;
    if (el && typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number') {
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const selected = text.slice(start, end);
      let replacement = '';
      let cursorStart = start;
      let cursorEnd = start;
      if (action.wrap) {
        const [prefix, suffix] = action.wrap;
        const inner = selected || '内容';
        replacement = `${prefix}${inner}${suffix}`;
        cursorStart = start + prefix.length;
        cursorEnd = cursorStart + inner.length;
      } else if (action.insert) {
        replacement = action.insert;
        cursorStart = start + replacement.length;
        cursorEnd = cursorStart;
      }
      const next = `${text.slice(0, start)}${replacement}${text.slice(end)}`;
      setCurrentCode(next);
      window.requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(cursorStart, cursorEnd);
      });
      return;
    }
    if (action.wrap) {
      setCurrentCode(`${text}${action.wrap[0]}内容${action.wrap[1]}`);
    } else if (action.insert) {
      setCurrentCode(`${text}${action.insert}`);
    }
  };

  const indentSelection = (direction: 'indent' | 'outdent') => {
    const el = editorRef.current;
    if (!el || typeof el.selectionStart !== 'number' || typeof el.selectionEnd !== 'number') {
      return;
    }
    const text = currentCode;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const lineStart = start === 0 ? 0 : text.lastIndexOf('\n', start - 1) + 1;
    const effectiveEnd = end > start && text[end - 1] === '\n' ? end - 1 : end;
    const lineEndIdx = text.indexOf('\n', effectiveEnd);
    const lineEnd = lineEndIdx === -1 ? text.length : lineEndIdx;
    const selectedBlock = text.slice(lineStart, lineEnd);
    const lines = selectedBlock.split('\n');

    let firstLineDelta = 0;
    let totalDelta = 0;
    const updatedLines = lines.map((line, idx) => {
      if (direction === 'indent') {
        if (idx === 0) firstLineDelta = 2;
        totalDelta += 2;
        return `  ${line}`;
      }
      const match = /^(?: {1,2}|\t)/.exec(line);
      const removed = match ? match[0].length : 0;
      if (idx === 0) firstLineDelta = -removed;
      totalDelta -= removed;
      return line.slice(removed);
    });

    if (totalDelta === 0) return;

    const next = `${text.slice(0, lineStart)}${updatedLines.join('\n')}${text.slice(lineEnd)}`;
    const nextStart = Math.max(lineStart, start + firstLineDelta);
    const nextEnd = Math.max(nextStart, end + totalDelta);
    setCurrentCode(next);
    window.requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(nextStart, nextEnd);
    });
  };

  const jumpToLine = (line: number) => {
    const el = editorRef.current;
    if (!el) return;
    const lines = currentCode.split('\n');
    const targetIdx = Math.max(0, Math.min(line - 1, lines.length - 1));
    let offset = 0;
    for (let i = 0; i < targetIdx; i++) {
      offset += lines[i].length + 1;
    }
    el.focus();
    el.setSelectionRange(offset, offset + (lines[targetIdx]?.length ?? 0));
  };

  const handleTranspile = async () => {
    setTranspiling(true);
    try {
      const res = await integrationsApi.transpileTelegramTemplate({
        event,
        standard_template: stdDraft,
      });
      setRichDraft(res.rich_html);
      setActiveTab('rich');
      setLastCodeTab('rich');
      notify?.('success', '已按普通模板重新转译为 Rich Message HTML');
    } catch (e) {
      notify?.('error', e instanceof Error ? e.message : '转译失败');
    } finally {
      setTranspiling(false);
    }
  };

  const handleSendTest = async (scenario: string) => {
    setTestingScenario(scenario);
    try {
      const nextCustomStd = { ...(telegramConfig.custom_templates ?? {}) };
      if (stdDraft.trim() === defaultStd.trim()) {
        delete nextCustomStd[event];
      } else {
        nextCustomStd[event] = stdDraft;
      }
      const nextCustomRich = { ...(telegramConfig.custom_rich_templates ?? {}) };
      if (richDraft.trim() === defaultRich.trim()) {
        delete nextCustomRich[event];
      } else {
        nextCustomRich[event] = richDraft;
      }
      const cleanedButtons = sanitizeButtonsDraft(buttonsDraft);
      const nextCustomButtons = { ...(telegramConfig.custom_inline_buttons ?? {}) };
      if (inlineButtonsEqual(cleanedButtons, defaultButtons)) {
        delete nextCustomButtons[event];
      } else {
        nextCustomButtons[event] = cleanedButtons;
      }
      const res = await integrationsApi.testTelegramTemplate({
        event,
        scenario,
        mode: previewCodeTab === 'rich' ? 'rich' : 'standard',
        telegram: {
          ...telegramConfig,
          emby_poster_style: posterStyleDraft,
          custom_templates: nextCustomStd,
          custom_rich_templates: nextCustomRich,
          custom_inline_buttons: nextCustomButtons,
        },
      });
      notify?.('success', res.message);
    } catch (e) {
      notify?.('error', e instanceof Error ? e.message : '发送测试消息失败');
    } finally {
      setTestingScenario('');
    }
  };

  const handleResetCurrent = () => {
    if (activeTab === 'buttons') {
      setButtonsDraft(cloneInlineButtonRows(defaultButtons));
      notify?.('info', '已恢复底部按钮默认配置');
      return;
    }
    if (activeTab === 'rich') {
      setRichDraft(defaultRich);
    } else {
      setStdDraft(defaultStd);
    }
    notify?.('info', `已恢复「${activeTab === 'rich' ? 'Rich Message' : '普通模板'}」预设默认`);
  };

  const effectiveEditingTemplate = detachedNew ? null : editingTemplate;

  const handleStartBlank = () => {
    setDetachedNew(true);
    setStdDraft(getBlankTemplate(event, 'standard'));
    setRichDraft(getBlankTemplate(event, 'rich'));
    setButtonsDraft(cloneInlineButtonRows(defaultButtons));
    setTemplateName(`${eventMeta.label} · 自定义模板`);
    setShowSaveAsBar(true);
    notify?.('info', '已切换为空白模板骨架，可自由编写并另存为我的模板');
  };

  const handleSaveNamedTemplate = () => {
    if (!onSaveAsTemplate) return;
    if (validation && !validation.valid) {
      const total = validation.standard_errors.length + validation.rich_errors.length;
      notify?.('error', `当前模板存在 ${total} 处语法错误，请修正后再保存`);
      return;
    }
    const cleanName = templateName.trim() || `${eventMeta.label} · 自定义模板`;
    const cleanedButtons = sanitizeButtonsDraft(buttonsDraft);
    onSaveAsTemplate({
      id: effectiveEditingTemplate?.id,
      name: cleanName,
      event,
      standardTemplate: stdDraft,
      richHtml: richDraft,
      inlineButtons: inlineButtonsEqual(cleanedButtons, defaultButtons) ? null : cleanedButtons,
    });
    onClose();
  };

  const handleSave = () => {
    if (validation && !validation.valid) {
      const total = validation.standard_errors.length + validation.rich_errors.length;
      notify?.('error', `当前模板存在 ${total} 处语法错误，请修正后再保存`);
      if (validation.rich_errors.length > 0 && activeTab !== 'rich') {
        handleSelectTab('rich');
      } else if (validation.standard_errors.length > 0 && activeTab !== 'standard') {
        handleSelectTab('standard');
      }
      return;
    }
    const cleanedButtons = sanitizeButtonsDraft(buttonsDraft);
    const customButtonsValue = inlineButtonsEqual(cleanedButtons, defaultButtons)
      ? null
      : cleanedButtons;
    if (effectiveEditingTemplate && onSaveAsTemplate) {
      onSaveAsTemplate({
        id: effectiveEditingTemplate.id,
        name: templateName.trim() || effectiveEditingTemplate.name,
        event,
        standardTemplate: stdDraft,
        richHtml: richDraft,
        inlineButtons: customButtonsValue,
      });
      onClose();
      return;
    }
    onApply({
      standardTemplate: stdDraft.trim() === defaultStd.trim() ? '' : stdDraft,
      richHtml: richDraft.trim() === defaultRich.trim() ? '' : richDraft,
      inlineButtons: customButtonsValue,
    });
    onClose();
  };

  const visibleTools = TOOLBAR_ACTIONS.filter((t) => previewCodeTab === 'rich' || !t.richOnly);
  const stdCustomized = stdDraft.trim() !== defaultStd.trim();
  const richCustomized = richDraft.trim() !== defaultRich.trim();
  const buttonsCustomized = !inlineButtonsEqual(sanitizeButtonsDraft(buttonsDraft), defaultButtons);
  const totalButtonsCount = buttonsDraft.reduce((acc, row) => acc + row.length, 0);
  const previewButtons = open
    ? resolveInlineButtonsPreview(buttonsDraft, event, activeScenario.key)
    : [];
  const totalErrors =
    (validation?.standard_errors.length ?? 0) + (validation?.rich_errors.length ?? 0);

  return (
    <Modal
      open={open}
      title="通知模板工作台"
      subtitle={`${eventMeta.label} · ${eventMeta.subtitle}`}
      headerIcon={
        <span className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-surface-subtle text-ink-primary">
          <Code2 className="h-4.5 w-4.5" aria-hidden="true" />
        </span>
      }
      closeLabel="关闭模板工作台"
      widthCls="max-w-[1240px]"
      heightCls="h-[100dvh] sm:h-[90dvh] sm:max-h-[860px]"
      contentClassName="rounded-none sm:rounded-2xl"
      bodyClassName="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden"
      footerClassName="shrink-0 flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/40 px-4 py-3 sm:px-5"
      onClose={onClose}
      onEscapeKeyDown={(e) => {
        if (showVarMenu) {
          e.preventDefault();
          setShowVarMenu(false);
          return;
        }
        if (showSyntaxHelp) {
          e.preventDefault();
          setShowSyntaxHelp(false);
        }
      }}
      footer={
        open ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {scenarios.map((sc) => (
                <button
                  key={sc.key}
                  type="button"
                  disabled={testingScenario !== ''}
                  onClick={() => void handleSendTest(sc.key)}
                  className={btnSecondaryCls}
                >
                  <Send className="h-3.5 w-3.5" aria-hidden="true" />
                  {testingScenario === sc.key ? '发送中...' : `测试 · ${sc.label}`}
                </button>
              ))}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {onSaveAsTemplate && !showSaveAsBar && (
                <button
                  type="button"
                  onClick={() => {
                    if (!templateName.trim()) {
                      setTemplateName(`${eventMeta.label} · 自定义模板`);
                    }
                    setShowSaveAsBar(true);
                  }}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1.5 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                >
                  <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
                  另存为模板
                </button>
              )}
              <button
                type="button"
                onClick={handleResetCurrent}
                className="inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
              >
                <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
                恢复预设
              </button>
              <button type="button" onClick={onClose} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={validating || totalErrors > 0}
                onClick={handleSave}
                className={btnPrimaryCls}
              >
                应用模板
              </button>
            </div>
          </>
        ) : undefined
      }
    >
      {open ? (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/40 px-4 py-2 sm:px-5">
            <Tabs.Root
              value={activeTab}
              onValueChange={(nextValue) => handleSelectTab(nextValue as StudioTab)}
              activationMode="automatic"
            >
              <Tabs.List
                loop
                aria-label="模板编辑模式"
                className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
              >
                <Tabs.Trigger
                  value="standard"
                  id={`${studioTabsId}-tab-standard`}
                  aria-controls={activeTab === 'standard' ? `${studioTabsId}-panel` : undefined}
                  className={`min-h-[26px] rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                    activeTab === 'standard'
                      ? 'bg-surface-card text-ink-primary shadow-2xs'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  普通模板
                  {stdCustomized && <span className="ml-1 text-ink-success">•</span>}
                </Tabs.Trigger>
                <Tabs.Trigger
                  value="rich"
                  id={`${studioTabsId}-tab-rich`}
                  aria-controls={activeTab === 'rich' ? `${studioTabsId}-panel` : undefined}
                  className={`min-h-[26px] rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                    activeTab === 'rich'
                      ? 'bg-surface-card text-ink-primary shadow-2xs'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  Rich Message
                  {richCustomized && <span className="ml-1 text-ink-success">•</span>}
                </Tabs.Trigger>
                <Tabs.Trigger
                  value="buttons"
                  id={`${studioTabsId}-tab-buttons`}
                  aria-controls={activeTab === 'buttons' ? `${studioTabsId}-panel` : undefined}
                  className={`min-h-[26px] rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                    activeTab === 'buttons'
                      ? 'bg-surface-card text-ink-primary shadow-2xs'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  底部按钮
                  {totalButtonsCount > 0 && (
                    <span className="ml-1 text-[10.5px] opacity-70 tabular-nums">
                      ({totalButtonsCount})
                    </span>
                  )}
                  {buttonsCustomized && <span className="ml-0.5 text-ink-success">•</span>}
                </Tabs.Trigger>
              </Tabs.List>
            </Tabs.Root>

            <div className="flex flex-wrap items-center gap-2">
              {onSaveAsTemplate && (
                <button
                  type="button"
                  onClick={handleStartBlank}
                  className="inline-flex min-h-[28px] items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                >
                  <FilePlus2 className="h-3.5 w-3.5" aria-hidden="true" />
                  新建空白
                </button>
              )}
              <button
                type="button"
                disabled={transpiling}
                onClick={() => void handleTranspile()}
                className="inline-flex min-h-[28px] items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${transpiling ? 'animate-spin' : ''}`}
                  aria-hidden="true"
                />
                按普通模板重新转译
              </button>
              <DisclosureButton
                expanded={showSyntaxHelp}
                controlsId={syntaxHelpId}
                onClick={() => setShowSyntaxHelp((v) => !v)}
                className={`inline-flex min-h-[28px] items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors ${
                  showSyntaxHelp
                    ? 'border-border-strong bg-surface-subtle text-ink-primary'
                    : 'border-border-subtle bg-surface-card text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <HelpCircle className="h-3.5 w-3.5" aria-hidden="true" />
                语法说明
              </DisclosureButton>
            </div>
          </div>

          {showSyntaxHelp && (
            <div
              id={syntaxHelpId}
              className="border-b border-border-subtle bg-surface-subtle/60 px-4 py-2.5 text-[11.5px] leading-relaxed text-ink-secondary sm:px-5"
            >
              <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                <div>
                  <div className="font-semibold text-ink-primary mb-0.5">条件与变量语法</div>
                  <div>
                    使用 <code>{'{{变量名}}'}</code> 输出参数（普通变量自动 HTML 转义，带{' '}
                    <code>_html</code> 后缀变量直接输出结构）；条件判断支持嵌套{' '}
                    <code>{'{{#if 变量}}...{{else}}...{{/if}}'}</code>。
                  </div>
                </div>
                <div>
                  <div className="font-semibold text-ink-primary mb-0.5">Rich Message 全量元素</div>
                  <div>
                    支持全部 Bot API 10.1+ 元素：<code>&lt;p&gt;</code>、
                    <code>&lt;h1&gt;–&lt;h6&gt;</code>、
                    <code>&lt;table bordered striped compact&gt;</code>（含 <code>colspan</code>）、
                    <code>&lt;details&gt;/&lt;summary&gt;</code>、
                    <code>&lt;pre&gt;&lt;code class=&quot;language-diff&quot;&gt;</code>、
                    <code>&lt;mark&gt;</code>、<code>&lt;tg-spoiler&gt;</code>、
                    <code>&lt;tg-time&gt;</code>、<code>&lt;tg-button-row&gt;</code>、
                    <code>&lt;blockquote&gt;</code>、<code>&lt;footer&gt;</code>。
                  </div>
                </div>
                <div>
                  <div className="font-semibold text-ink-primary mb-0.5">手机端防折行技巧</div>
                  <div>
                    表格左列图标与文字间使用不间断空格 <code>\u00A0</code>
                    （工具栏插入的表格已自带），避免窄屏折成两行；单格 <code>&lt;td&gt;</code>{' '}
                    内不可嵌套 <code>&lt;p&gt;</code>/<code>&lt;table&gt;</code> 等块级标签。
                  </div>
                </div>
              </div>
            </div>
          )}

          {activeTab !== 'buttons' && (
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-3 sm:px-5 py-2">
              <div className="flex items-center gap-1 overflow-x-auto sf-no-scrollbar max-w-full">
                {visibleTools.map((tool) => (
                  <button
                    key={tool.key}
                    type="button"
                    title={tool.title}
                    aria-label={tool.title}
                    onClick={() => applyEditAtCursor(tool)}
                    className="inline-flex shrink-0 h-8 sm:h-7 min-w-[30px] sm:min-w-[28px] items-center justify-center rounded-md border border-transparent px-1.5 font-mono text-xs font-medium text-ink-secondary hover:border-border-subtle hover:bg-surface-subtle hover:text-ink-primary transition-colors"
                  >
                    {tool.label}
                  </button>
                ))}

                <div className="mx-1 h-4 w-px bg-border-subtle" />

                <PopoverMenu
                  open={showVarMenu}
                  onOpenChange={(nextOpen) => {
                    if (nextOpen) {
                      restoreEditorFocusRef.current = false;
                    }
                    setShowVarMenu(nextOpen);
                  }}
                  container={varMenuContainer}
                  onCloseAutoFocus={(event) => {
                    if (restoreEditorFocusRef.current) {
                      restoreEditorFocusRef.current = false;
                      event.preventDefault();
                      if (document.activeElement !== editorRef.current) {
                        editorRef.current?.focus();
                      }
                    }
                  }}
                  align="start"
                  sideOffset={6}
                  ariaLabel="插入模板变量"
                  className="w-[min(340px,calc(100vw-2rem))] max-h-[360px] overflow-y-auto rounded-xl border border-border-subtle bg-surface-card p-2 shadow-xl"
                  trigger={
                    <button
                      type="button"
                      className="inline-flex h-7 items-center gap-1 rounded-md border border-border-subtle bg-surface-subtle/70 px-2.5 text-xs font-medium text-ink-info hover:border-border-strong transition-colors"
                    >
                      <span className="font-mono" aria-hidden="true">
                        {'{x}'}
                      </span>
                      插入变量
                      <ChevronDown className="h-3 w-3" aria-hidden="true" />
                    </button>
                  }
                >
                  <div className="space-y-2.5">
                    {groupedVariables.map(([groupName, items]) => (
                      <div key={groupName}>
                        <div className="px-2 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-ink-muted">
                          {groupName}
                        </div>
                        <div className="space-y-0.5">
                          {items.map((v) => (
                            <PopoverMenuItem
                              key={v.token}
                              onSelect={() => {
                                restoreEditorFocusRef.current = true;
                                applyEditAtCursor({ insert: v.token });
                                setShowVarMenu(false);
                              }}
                              className="flex w-full cursor-pointer items-start justify-between gap-2 rounded-lg px-2 py-1.5 text-left outline-none data-[highlighted]:bg-surface-subtle hover:bg-surface-subtle transition-colors"
                            >
                              <div className="min-w-0">
                                <div className="text-xs font-medium text-ink-primary">
                                  {v.label}
                                </div>
                                <div className="text-[10.5px] text-ink-muted truncate">
                                  {v.desc}
                                </div>
                              </div>
                              <code className="shrink-0 rounded bg-surface-canvas px-1.5 py-0.5 font-mono text-[10.5px] text-ink-info">
                                {v.token}
                              </code>
                            </PopoverMenuItem>
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                </PopoverMenu>
              </div>

              <ToggleButtonGroup
                ariaLabel="视图模式"
                className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
              >
                {(
                  [
                    { key: 'code', label: '源码', Icon: Code2 },
                    { key: 'split', label: '分屏', Icon: Columns2 },
                    { key: 'preview', label: '预览', Icon: Eye },
                  ] as const
                ).map(({ key, label, Icon }) => (
                  <ToggleButton
                    key={key}
                    pressed={viewMode === key}
                    onClick={() => setViewMode(key)}
                    className={`inline-flex min-h-[26px] items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                      viewMode === key
                        ? 'bg-surface-card text-ink-primary shadow-2xs'
                        : 'text-ink-muted hover:text-ink-primary'
                    }`}
                  >
                    <Icon className="h-3 w-3" aria-hidden="true" />
                    {label}
                  </ToggleButton>
                ))}
              </ToggleButtonGroup>
            </div>
          )}

          <div
            id={`${studioTabsId}-panel`}
            role="tabpanel"
            aria-labelledby={`${studioTabsId}-tab-${activeTab}`}
            className="flex-1 min-h-0 flex flex-col lg:flex-row overflow-hidden"
          >
            {viewMode !== 'preview' && activeTab === 'buttons' && (
              <div
                className={`flex flex-col min-h-0 min-w-0 ${
                  viewMode === 'split'
                    ? 'lg:w-[56%] lg:border-r border-border-subtle flex-1'
                    : 'flex-1'
                }`}
              >
                <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4">
                  <span className="text-xs font-medium text-ink-secondary truncate">
                    底部内联跳转按钮（Inline Keyboard）
                  </span>
                  <button
                    type="button"
                    disabled={buttonsDraft.length >= 8}
                    onClick={addButtonRow}
                    className="inline-flex items-center gap-1 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-primary hover:border-border-strong disabled:opacity-45 transition-colors"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    添加一行
                  </button>
                </div>
                <div className="flex-1 overflow-y-auto p-4 space-y-3 bg-surface-canvas/50">
                  <div className="text-[11px] text-ink-muted">
                    支持在文案与链接中引用变量（如 <code>{'{{emby_url}}'}</code>、
                    <code>{'{{tmdb_url}}'}</code>、<code>{'{{imdb_url}}'}</code>
                    ）；变量值为空时自动隐藏该按钮。
                  </div>

                  {telegramConfig.enable_inline_buttons === false && (
                    <div className="rounded-lg border border-amber-400/40 bg-amber-500/10 px-3 py-2 text-[11.5px] text-amber-700 dark:text-amber-300">
                      当前通道的「内联按钮」总开关处于关闭状态，请在通道页高级选项中开启后才会随通知下发。
                    </div>
                  )}

                  {buttonsDraft.length === 0 ? (
                    <div className="rounded-xl border border-dashed border-border-subtle bg-surface-card/60 px-4 py-8 text-center space-y-2">
                      <div className="text-xs text-ink-muted">
                        当前事件未配置底部按钮（发送消息时不附带按钮）。
                      </div>
                      <button type="button" onClick={addButtonRow} className={btnPrimaryCls}>
                        <Plus className="h-3.5 w-3.5" />
                        添加第一行按钮
                      </button>
                    </div>
                  ) : (
                    <div className="space-y-3">
                      {buttonsDraft.map((row, rowIdx) => (
                        <div
                          key={`edit-row-${rowIdx}`}
                          className="rounded-xl border border-border-subtle bg-surface-card p-3 space-y-2.5"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-[11px] font-semibold text-ink-muted">
                              第 {rowIdx + 1} 行（{row.length} / 4）
                            </span>
                            <div className="flex items-center gap-2">
                              {row.length < 4 && (
                                <button
                                  type="button"
                                  onClick={() => addButtonInRow(rowIdx)}
                                  className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-info hover:underline"
                                >
                                  <Plus className="h-3 w-3" />
                                  同行加按钮
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() => removeButtonRow(rowIdx)}
                                className="inline-flex items-center gap-0.5 text-[11px] text-ink-muted hover:text-rose-600 dark:hover:text-rose-400"
                              >
                                <Trash2 className="h-3 w-3" />
                                删行
                              </button>
                            </div>
                          </div>

                          <div className="space-y-2">
                            {row.map((btn, btnIdx) => (
                              <div
                                key={`edit-btn-${rowIdx}-${btnIdx}`}
                                className="rounded-lg border border-border-subtle/80 bg-surface-subtle/40 p-2.5 space-y-2"
                              >
                                <div className="grid grid-cols-1 sm:grid-cols-[1fr_1.4fr_auto] gap-2 items-center">
                                  <input
                                    type="text"
                                    aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 文字`}
                                    value={btn.text}
                                    onChange={(e) =>
                                      updateButtonField(rowIdx, btnIdx, { text: e.target.value })
                                    }
                                    placeholder="按钮文字（支持 Emoji）"
                                    className={`${inputCls} h-8 text-xs`}
                                  />
                                  <input
                                    type="text"
                                    aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 链接`}
                                    value={btn.url}
                                    onChange={(e) =>
                                      updateButtonField(rowIdx, btnIdx, { url: e.target.value })
                                    }
                                    placeholder="https://... 或 {{emby_url}}"
                                    className={`${inputCls} h-8 font-mono text-xs`}
                                  />
                                  <button
                                    type="button"
                                    onClick={() => removeButton(rowIdx, btnIdx)}
                                    title="删除该按钮"
                                    aria-label={`删除第 ${rowIdx + 1} 行按钮 ${btnIdx + 1}`}
                                    className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-border-subtle text-ink-muted hover:border-rose-400/50 hover:text-rose-600 dark:hover:text-rose-400 transition-colors"
                                  >
                                    <Trash2 className="h-3.5 w-3.5" />
                                  </button>
                                </div>

                                <div className="flex flex-wrap items-center justify-between gap-2">
                                  <ToggleButtonGroup
                                    ariaLabel={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 配色`}
                                    className="inline-flex items-center gap-1 text-[11px]"
                                  >
                                    <span className="text-ink-muted mr-1">配色</span>
                                    {BUTTON_STYLE_OPTIONS.map((opt) => (
                                      <ToggleButton
                                        key={opt.value || 'default'}
                                        pressed={(btn.style ?? '') === opt.value}
                                        onClick={() =>
                                          updateButtonField(rowIdx, btnIdx, { style: opt.value })
                                        }
                                        className={`inline-flex min-h-[24px] items-center rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                                          (btn.style ?? '') === opt.value
                                            ? 'border-border-strong bg-surface-accent text-ink-accent'
                                            : 'border-border-subtle bg-surface-card text-ink-muted hover:text-ink-primary'
                                        }`}
                                      >
                                        {opt.label}
                                      </ToggleButton>
                                    ))}
                                  </ToggleButtonGroup>

                                  {event === 'emby_event' && (
                                    <div className="flex flex-wrap items-center gap-1 text-[10.5px]">
                                      {(
                                        [
                                          { label: 'Emby 播放', token: '{{emby_url}}' },
                                          { label: 'TMDB', token: '{{tmdb_url}}' },
                                          { label: 'IMDb', token: '{{imdb_url}}' },
                                        ] as const
                                      ).map((chip) => (
                                        <button
                                          key={chip.token}
                                          type="button"
                                          onClick={() =>
                                            updateButtonField(rowIdx, btnIdx, { url: chip.token })
                                          }
                                          className="inline-flex min-h-[24px] items-center rounded border border-border-subtle bg-surface-card px-1.5 py-0.5 text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                                        >
                                          填入 {chip.label}
                                        </button>
                                      ))}
                                    </div>
                                  )}
                                </div>
                              </div>
                            ))}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {viewMode !== 'preview' && activeTab !== 'buttons' && (
              <div
                className={`flex flex-col min-h-0 min-w-0 ${
                  viewMode === 'split'
                    ? 'lg:w-[56%] lg:border-r border-border-subtle flex-1'
                    : 'flex-1'
                }`}
              >
                <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4 text-xs">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <span className="font-medium text-ink-secondary truncate">
                      {activeTab === 'rich' ? 'Rich Message HTML 源码' : '普通消息 HTML 源码'}
                    </span>
                    <span className="shrink-0 text-[11px] text-ink-muted">
                      Tab 切换焦点 · Ctrl+] 缩进
                    </span>
                  </div>
                  <div className="flex items-center gap-2.5 shrink-0">
                    <div
                      role={validationError ? 'alert' : 'status'}
                      aria-live={validationError ? 'assertive' : 'polite'}
                      aria-atomic="true"
                      className="inline-flex items-center"
                    >
                      {validating ? (
                        <span className="inline-flex items-center gap-1.5 text-[11px] text-ink-muted">
                          <RefreshCw className="h-3 w-3 animate-spin" aria-hidden="true" />
                          校验中…
                        </span>
                      ) : validationError ? (
                        <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-warning">
                          <AlertTriangle className="h-3 w-3 shrink-0" aria-hidden="true" />
                          校验暂不可用
                        </span>
                      ) : activeErrors.length > 0 ? (
                        <span className="inline-flex items-center gap-1 text-[11px] font-medium text-rose-600 dark:text-rose-400">
                          <AlertCircle className="h-3 w-3 shrink-0" aria-hidden="true" />
                          {activeErrors.length} 处语法错误
                        </span>
                      ) : (
                        <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-success">
                          <CheckCircle2 className="h-3 w-3 shrink-0" aria-hidden="true" />
                          语法检测通过
                        </span>
                      )}
                    </div>
                    <span className="text-[11px] text-ink-muted tabular-nums">
                      {currentCode.length} 字符
                    </span>
                  </div>
                </div>

                <div className="relative m-2 flex flex-1 min-h-0 overflow-hidden rounded-lg border border-border-subtle/80 bg-surface-canvas/70 focus-within:ring-2 focus-within:ring-[var(--focus-ring-color)] focus-within:ring-offset-1 focus-within:ring-offset-[rgb(var(--surface-card))] forced-colors:focus-within:outline forced-colors:focus-within:outline-2 forced-colors:focus-within:outline-[Highlight]">
                  <div
                    ref={gutterRef}
                    aria-hidden="true"
                    className="select-none overflow-hidden border-r border-border-subtle/70 bg-surface-subtle/40 px-2.5 py-3 text-right font-mono text-[12.5px] leading-[22px] text-ink-muted tabular-nums"
                  >
                    {Array.from({ length: lineCount }, (_, idx) => (
                      <div key={idx} className="h-[22px] leading-[22px]">
                        {idx + 1}
                      </div>
                    ))}
                  </div>
                  <div className="relative flex-1 min-w-0 overflow-hidden">
                    <pre
                      ref={highlightRef}
                      aria-hidden="true"
                      className="pointer-events-none absolute inset-0 m-0 overflow-hidden whitespace-pre px-3.5 py-3 font-mono text-[12.5px] leading-[22px] text-ink-primary"
                    >
                      {highlightTelegramTemplate(currentCode)}
                      {'\n'}
                    </pre>
                    <textarea
                      ref={editorRef}
                      aria-label={
                        activeTab === 'rich' ? 'Rich Message HTML 源码' : '普通消息 HTML 源码'
                      }
                      value={currentCode}
                      onChange={(e) => setCurrentCode(e.target.value)}
                      onScroll={(e) => {
                        if (gutterRef.current) {
                          gutterRef.current.scrollTop = e.currentTarget.scrollTop;
                        }
                        if (highlightRef.current) {
                          highlightRef.current.scrollTop = e.currentTarget.scrollTop;
                          highlightRef.current.scrollLeft = e.currentTarget.scrollLeft;
                        }
                      }}
                      onKeyDown={(e) => {
                        if ((e.ctrlKey || e.metaKey) && !e.altKey) {
                          if (e.key === ']' || e.code === 'BracketRight') {
                            e.preventDefault();
                            indentSelection('indent');
                          } else if (e.key === '[' || e.code === 'BracketLeft') {
                            e.preventDefault();
                            indentSelection('outdent');
                          }
                        }
                      }}
                      spellCheck={false}
                      className="relative z-10 h-full w-full resize-none bg-transparent px-3.5 py-3 font-mono text-[12.5px] leading-[22px] text-transparent caret-slate-900 dark:caret-slate-100 selection:bg-emerald-500/25 focus:outline-none overflow-auto whitespace-pre"
                    />
                  </div>
                </div>

                {(validationError || activeErrors.length > 0 || activeWarnings.length > 0) && (
                  <div className="shrink-0 border-t border-border-subtle bg-surface-subtle/50 px-4 py-2 text-xs">
                    {validationError ? (
                      <div className="flex items-center gap-1.5 text-ink-warning">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                        <span>校验服务暂不可用：{validationError}</span>
                      </div>
                    ) : activeErrors.length > 0 ? (
                      <div className="space-y-1 max-h-24 overflow-y-auto">
                        {activeErrors.map((err, idx) => (
                          <button
                            key={idx}
                            type="button"
                            onClick={() => jumpToLine(err.line)}
                            className="flex w-full items-start gap-1.5 text-left text-rose-600 dark:text-rose-400 hover:underline"
                          >
                            <AlertCircle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
                            <span>
                              第 {err.line} 行第 {err.column} 列：{err.message}
                            </span>
                          </button>
                        ))}
                      </div>
                    ) : (
                      <div className="space-y-0.5 max-h-16 overflow-y-auto">
                        {activeWarnings.map((w, idx) => (
                          <button
                            key={idx}
                            type="button"
                            onClick={() => jumpToLine(w.line)}
                            className="flex w-full items-start gap-1.5 text-left text-[11px] text-ink-warning hover:underline"
                          >
                            <AlertTriangle className="h-3 w-3 mt-0.5 shrink-0" />
                            <span>
                              第 {w.line} 行提示：{w.message}
                            </span>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            )}

            {viewMode !== 'code' && (
              <div
                className={`flex flex-col min-h-0 overflow-hidden bg-surface-subtle/20 ${
                  viewMode === 'split' ? 'lg:w-[44%]' : 'flex-1'
                }`}
              >
                <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4">
                  <ToggleButtonGroup
                    ariaLabel="预览场景"
                    className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
                  >
                    {scenarios.map((sc) => (
                      <ToggleButton
                        key={sc.key}
                        pressed={activeScenario.key === sc.key}
                        onClick={() => setScenarioKey(sc.key)}
                        className={`inline-flex min-h-[26px] items-center rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                          activeScenario.key === sc.key
                            ? 'bg-surface-card text-ink-primary shadow-2xs'
                            : 'text-ink-muted hover:text-ink-primary'
                        }`}
                      >
                        {sc.label}
                      </ToggleButton>
                    ))}
                  </ToggleButtonGroup>
                  <span className="text-[11px] font-medium text-ink-muted">
                    {previewCodeTab === 'rich' ? 'Telegram Rich 预览' : '普通消息 HTML 预览'}
                  </span>
                </div>

                <div className="flex-1 overflow-y-auto p-4">
                  <TelegramRichPreview
                    htmlText={livePreviewHtml}
                    parseMode={previewCodeTab === 'rich' ? 'rich' : 'standard'}
                    isEmbyEvent={event === 'emby_event'}
                    showEmbyButtons={telegramConfig.enable_inline_buttons !== false}
                    inlineButtons={previewButtons}
                    posterStyle={posterStyleDraft}
                    onPosterStyleChange={
                      event === 'emby_event' ? handlePosterStyleSwitch : undefined
                    }
                    scenarioKey={activeScenario.key}
                    posterTitle={
                      activeScenario.sampleVars.header_name || activeScenario.sampleVars.title
                    }
                    className="min-h-full"
                  />
                </div>
              </div>
            )}
          </div>

          {onSaveAsTemplate && showSaveAsBar && (
            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/60 px-4 py-2 sm:px-5">
              <label className="flex flex-1 min-w-[200px] items-center gap-2 text-xs text-ink-secondary">
                <FolderPlus className="h-3.5 w-3.5 text-ink-success shrink-0" aria-hidden="true" />
                <span className="whitespace-nowrap font-medium">模板名称</span>
                <input
                  type="text"
                  aria-label="自定义模板名称"
                  value={templateName}
                  onChange={(e) => setTemplateName(e.target.value)}
                  placeholder="例如：我的 4K 追番画报"
                  className={`${inputCls} lg:h-7 lg:text-xs max-w-xs`}
                />
              </label>
              <button
                type="button"
                disabled={validating || totalErrors > 0}
                onClick={handleSaveNamedTemplate}
                className={btnPrimaryCls}
              >
                {editingTemplate ? '更新并应用此模板' : '保存为我的模板并应用'}
              </button>
            </div>
          )}
          <div ref={setVarMenuContainer} />
        </>
      ) : null}
    </Modal>
  );
}
