import { useEffect, useMemo, useReducer } from 'react';
import { ArrowRight, Loader2, Wand2 } from 'lucide-react';
import type { FmBatchRenamePreviewRow, FmBatchRenameRule, FmEntry } from '../../../types';
import { api } from '../../../api';
import { Modal, UnderlineTabs, btnPrimaryCls, btnSecondaryCls, inputCls } from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

type BatchRenameMode = 'replace' | 'episode' | 'affix' | 'sequence';

interface BatchRenameRuleState {
  mode: BatchRenameMode;
  find: string;
  replace: string;
  useRegex: boolean;
  caseSensitive: boolean;
  includeExt: boolean;
  prefix: string;
  suffix: string;
  trimStart: number;
  trimEnd: number;
  title: string;
  season: string;
  epOffset: number;
  epPad: number;
  keepTags: boolean;
  episodeTpl: string;
  startNum: number;
  step: number;
  seqTpl: string;
}

interface BatchRenameState {
  rule: BatchRenameRuleState;
  rows: FmBatchRenamePreviewRow[];
  loading: boolean;
  previewErr: string;
  executing: boolean;
}

type SetRuleFieldAction = {
  [K in keyof BatchRenameRuleState]: {
    type: 'SET_RULE_FIELD';
    field: K;
    value: BatchRenameRuleState[K];
  };
}[keyof BatchRenameRuleState];

type BatchRenameAction =
  | SetRuleFieldAction
  | { type: 'PREVIEW_START' }
  | { type: 'PREVIEW_SUCCESS'; rows: FmBatchRenamePreviewRow[] }
  | { type: 'PREVIEW_ERROR'; error: string }
  | { type: 'EXECUTE_START' }
  | { type: 'EXECUTE_END' };

const initialBatchRenameState: BatchRenameState = {
  rule: {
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
  },
  rows: [],
  loading: false,
  previewErr: '',
  executing: false,
};

function batchRenameReducer(state: BatchRenameState, action: BatchRenameAction): BatchRenameState {
  switch (action.type) {
    case 'SET_RULE_FIELD':
      return {
        ...state,
        rule: {
          ...state.rule,
          [action.field]: action.value,
        },
      };
    case 'PREVIEW_START':
      return { ...state, loading: true, previewErr: '' };
    case 'PREVIEW_SUCCESS':
      return { ...state, rows: action.rows, loading: false };
    case 'PREVIEW_ERROR':
      return { ...state, previewErr: action.error, loading: false };
    case 'EXECUTE_START':
      return { ...state, executing: true };
    case 'EXECUTE_END':
      return { ...state, executing: false };
  }
}

export function BatchRenameModal({
  medium,
  driveId,
  items,
  onClose,
  onDone,
  notify,
}: {
  medium: string;
  driveId: string;
  items: FmEntry[];
  onClose: () => void;
  onDone: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [state, dispatch] = useReducer(batchRenameReducer, initialBatchRenameState);
  const { rule: ruleState, rows, loading, previewErr, executing } = state;

  const setRuleField = <K extends keyof BatchRenameRuleState>(
    field: K,
    value: BatchRenameRuleState[K]
  ) => {
    dispatch({ type: 'SET_RULE_FIELD', field, value } as SetRuleFieldAction);
  };

  const rule: FmBatchRenameRule = useMemo(
    () => ({
      mode: ruleState.mode,
      find: ruleState.find,
      replace: ruleState.replace,
      use_regex: ruleState.useRegex,
      case_sensitive: ruleState.caseSensitive,
      include_ext: ruleState.includeExt,
      prefix: ruleState.prefix,
      suffix: ruleState.suffix,
      trim_start: Number(ruleState.trimStart) || 0,
      trim_end: Number(ruleState.trimEnd) || 0,
      title: ruleState.title,
      season: ruleState.season.trim() ? Number(ruleState.season) : null,
      ep_offset: Number(ruleState.epOffset) || 0,
      ep_pad: Number(ruleState.epPad) || 2,
      keep_tags: ruleState.keepTags,
      start_num: Number(ruleState.startNum) || 1,
      step: Math.max(1, Number(ruleState.step) || 1),
      template: ruleState.mode === 'episode' ? ruleState.episodeTpl : ruleState.seqTpl,
    }),
    [ruleState]
  );

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(async () => {
      dispatch({ type: 'PREVIEW_START' });
      try {
        const res = await api.fmBatchRenamePreview({
          medium,
          drive_id: driveId,
          items: items.map((it) => ({
            id: it.id,
            name: it.name,
            is_dir: it.is_dir,
            parent_id: it.parent_id,
          })),
          rule,
        });
        if (!cancelled) dispatch({ type: 'PREVIEW_SUCCESS', rows: res });
      } catch (e: unknown) {
        if (!cancelled) dispatch({ type: 'PREVIEW_ERROR', error: getErrorMessage(e, '预览失败') });
      }
    }, 180);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [medium, driveId, items, rule]);

  const conflictCount = rows.filter((r) => Boolean(r.conflict)).length;
  const changedCount = rows.filter((r) => r.changed).length;

  const handleExecute = async () => {
    if (conflictCount > 0 || changedCount === 0) return;
    dispatch({ type: 'EXECUTE_START' });
    try {
      const res = await api.fmBatchRenameExecute({
        medium,
        drive_id: driveId,
        items: rows,
      });
      if (res.failed > 0) {
        notify(
          'error',
          `重命名完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`
        );
      } else {
        notify('success', `已批量重命名 ${res.succeeded} 个项目`);
      }
      onDone();
      onClose();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '批量重命名失败'));
    } finally {
      dispatch({ type: 'EXECUTE_END' });
    }
  };

  return (
    <Modal
      title={`智能批量重命名（已选 ${items.length} 项 · ${medium === 'gdrive' ? 'Google Drive' : '本地文件'}）`}
      widthCls="max-w-4xl"
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-ink-muted">
            {conflictCount > 0 ? (
              <span className="text-red-600 dark:text-red-400 font-medium">
                发现 {conflictCount} 处名称冲突，请调整规则后再执行
              </span>
            ) : (
              <span>
                将修改 <strong className="text-slate-800 dark:text-zinc-100">{changedCount}</strong>{' '}
                / {rows.length} 项
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {executing ? '后台运行并关闭' : '取消'}
            </button>
            <button
              type="button"
              onClick={() => void handleExecute()}
              disabled={
                executing ||
                loading ||
                conflictCount > 0 ||
                changedCount === 0 ||
                Boolean(previewErr)
              }
              className={btnPrimaryCls}
            >
              {executing ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Wand2 className="h-3.5 w-3.5" />
              )}
              执行重命名 ({changedCount})
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        <UnderlineTabs
          active={ruleState.mode}
          onChange={(nextMode) => setRuleField('mode', nextMode)}
          tabs={[
            { key: 'episode', label: '剧集智能格式化' },
            { key: 'replace', label: '查找替换 / 正则' },
            { key: 'affix', label: '前后缀与裁剪' },
            { key: 'sequence', label: '序号重排' },
          ]}
        />

        {ruleState.mode === 'episode' && (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div className="sm:col-span-2">
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                剧名（留空自动提取）
              </label>
              <input
                value={ruleState.title}
                onChange={(e) => setRuleField('title', e.target.value)}
                placeholder="例如：葬送的芙莉莲"
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                季号 (S)
              </label>
              <input
                type="number"
                min={0}
                value={ruleState.season}
                onChange={(e) => setRuleField('season', e.target.value)}
                placeholder="自动"
                className={inputCls}
              />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  集数偏移
                </label>
                <input
                  type="number"
                  value={ruleState.epOffset}
                  onChange={(e) => setRuleField('epOffset', Number(e.target.value))}
                  className={inputCls}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  补零位数
                </label>
                <input
                  type="number"
                  min={1}
                  max={4}
                  value={ruleState.epPad}
                  onChange={(e) => setRuleField('epPad', Number(e.target.value))}
                  className={inputCls}
                />
              </div>
            </div>
            <div className="sm:col-span-3">
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                输出模板（支持 {'{title}'} {'{season}'} {'{ep}'} {'{tags}'} {'{ext}'}）
              </label>
              <input
                value={ruleState.episodeTpl}
                onChange={(e) => setRuleField('episodeTpl', e.target.value)}
                className={inputCls}
              />
            </div>
            <div className="flex items-end pb-1.5">
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={ruleState.keepTags}
                  onChange={(e) => setRuleField('keepTags', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                保留尾部分辨率/字幕标签
              </label>
            </div>
          </div>
        )}

        {ruleState.mode === 'replace' && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                查找内容
              </label>
              <input
                value={ruleState.find}
                onChange={(e) => setRuleField('find', e.target.value)}
                placeholder={ruleState.useRegex ? '正则表达式，如 \\[.*?\\]' : '需要替换的文本'}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                替换为
              </label>
              <input
                value={ruleState.replace}
                onChange={(e) => setRuleField('replace', e.target.value)}
                placeholder={ruleState.useRegex ? '支持 $1 $2 分组引用' : '留空表示删除'}
                className={inputCls}
              />
            </div>
            <div className="sm:col-span-2 flex flex-wrap items-center gap-5 pt-1">
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={ruleState.useRegex}
                  onChange={(e) => setRuleField('useRegex', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                启用正则表达式
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={ruleState.caseSensitive}
                  onChange={(e) => setRuleField('caseSensitive', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                区分大小写
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={ruleState.includeExt}
                  onChange={(e) => setRuleField('includeExt', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                同时匹配扩展名
              </label>
            </div>
          </div>
        )}

        {ruleState.mode === 'affix' && (
          <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                添加前缀
              </label>
              <input
                value={ruleState.prefix}
                onChange={(e) => setRuleField('prefix', e.target.value)}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                添加后缀（扩展名前）
              </label>
              <input
                value={ruleState.suffix}
                onChange={(e) => setRuleField('suffix', e.target.value)}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                裁去开头字符数
              </label>
              <input
                type="number"
                min={0}
                value={ruleState.trimStart}
                onChange={(e) => setRuleField('trimStart', Number(e.target.value))}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                裁去末尾字符数
              </label>
              <input
                type="number"
                min={0}
                value={ruleState.trimEnd}
                onChange={(e) => setRuleField('trimEnd', Number(e.target.value))}
                className={inputCls}
              />
            </div>
          </div>
        )}

        {ruleState.mode === 'sequence' && (
          <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                名称前缀 ({'{title}'})
              </label>
              <input
                value={ruleState.title}
                onChange={(e) => setRuleField('title', e.target.value)}
                placeholder="留空保留原名"
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                起始序号
              </label>
              <input
                type="number"
                min={0}
                value={ruleState.startNum}
                onChange={(e) => setRuleField('startNum', Number(e.target.value))}
                className={inputCls}
              />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  步长
                </label>
                <input
                  type="number"
                  min={1}
                  value={ruleState.step}
                  onChange={(e) => setRuleField('step', Number(e.target.value))}
                  className={inputCls}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  补零
                </label>
                <input
                  type="number"
                  min={1}
                  max={5}
                  value={ruleState.epPad}
                  onChange={(e) => setRuleField('epPad', Number(e.target.value))}
                  className={inputCls}
                />
              </div>
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                模板
              </label>
              <input
                value={ruleState.seqTpl}
                onChange={(e) => setRuleField('seqTpl', e.target.value)}
                className={inputCls}
              />
            </div>
          </div>
        )}

        {previewErr && (
          <div className="rounded-md border border-red-200 dark:border-red-900/60 bg-red-50 dark:bg-red-950/40 px-3 py-2 text-xs text-red-600 dark:text-red-300">
            {previewErr}
          </div>
        )}

        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 overflow-hidden">
          <div className="flex items-center justify-between bg-slate-50 dark:bg-zinc-900/90 px-3.5 py-2 border-b border-slate-200 dark:border-zinc-800 text-xs font-medium text-slate-600 dark:text-zinc-400">
            <span>重命名预览</span>
            {loading && <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-500" />}
          </div>
          <div className="max-h-72 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
            {rows.map((r) => (
              <div
                key={r.id}
                className={`grid grid-cols-[1fr_20px_1fr] items-center gap-2 px-3.5 py-2 text-xs ${
                  r.conflict
                    ? 'bg-red-50/70 dark:bg-red-950/30'
                    : r.changed
                      ? 'bg-blue-50/30 dark:bg-blue-950/15'
                      : ''
                }`}
              >
                <div
                  className="truncate font-mono text-slate-600 dark:text-zinc-400"
                  title={r.old_name}
                >
                  {r.old_name}
                </div>
                <ArrowRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                <div className="min-w-0">
                  <div
                    className={`truncate font-mono ${
                      r.conflict
                        ? 'text-red-600 dark:text-red-400 font-semibold'
                        : r.changed
                          ? 'text-blue-700 dark:text-blue-300 font-medium'
                          : 'text-ink-muted'
                    }`}
                    title={r.new_name}
                  >
                    {r.new_name}
                  </div>
                  {r.conflict && (
                    <div className="text-[11px] text-red-600 dark:text-red-400 mt-0.5">
                      {r.conflict}
                    </div>
                  )}
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </Modal>
  );
}
