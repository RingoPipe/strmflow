import React, { useEffect, useMemo, useState } from 'react';
import {
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  FileCode2,
  FileText,
  Folder,
  FolderPlus,
  FolderSync,
  Image as ImageIcon,
  Loader2,
  Play,
  RefreshCw,
  Save,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Wand2,
} from 'lucide-react';
import type {
  CloudLinkType,
  FmBatchRenamePreviewRow,
  FmBatchRenameRule,
  FmCompareStrmResp,
  FmEntry,
  FmListResp,
  FmLocalOrganizeResp,
  FmPreviewResp,
  FmStorageMedium,
  FmSyncSelectedResp,
  MetaConflictPolicy,
  MetaDownloadSource,
  StrmMode,
  SyncTask,
} from '../types';
import { api } from '../api';
import {
  Modal,
  UnderlineTabs,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  textareaCls,
  useConfirm,
} from './UiPrimitives';

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

// ============================================================================
// 1. Smart Batch Rename Modal
// ============================================================================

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
  const [mode, setMode] = useState<'replace' | 'episode' | 'affix' | 'sequence'>('episode');
  const [find, setFind] = useState('');
  const [replace, setReplace] = useState('');
  const [useRegex, setUseRegex] = useState(false);
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [includeExt, setIncludeExt] = useState(false);

  const [prefix, setPrefix] = useState('');
  const [suffix, setSuffix] = useState('');
  const [trimStart, setTrimStart] = useState(0);
  const [trimEnd, setTrimEnd] = useState(0);

  const [title, setTitle] = useState('');
  const [season, setSeason] = useState<string>('1');
  const [epOffset, setEpOffset] = useState<number>(0);
  const [epPad, setEpPad] = useState<number>(2);
  const [keepTags, setKeepTags] = useState<boolean>(true);
  const [episodeTpl, setEpisodeTpl] = useState('{title} S{season}E{ep}{tags}{ext}');

  const [startNum, setStartNum] = useState<number>(1);
  const [step, setStep] = useState<number>(1);
  const [seqTpl, setSeqTpl] = useState('{title} {num}{ext}');

  const [rows, setRows] = useState<FmBatchRenamePreviewRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [previewErr, setPreviewErr] = useState('');
  const [executing, setExecuting] = useState(false);

  const rule: FmBatchRenameRule = useMemo(
    () => ({
      mode,
      find,
      replace,
      use_regex: useRegex,
      case_sensitive: caseSensitive,
      include_ext: includeExt,
      prefix,
      suffix,
      trim_start: Number(trimStart) || 0,
      trim_end: Number(trimEnd) || 0,
      title,
      season: season.trim() ? Number(season) : null,
      ep_offset: Number(epOffset) || 0,
      ep_pad: Number(epPad) || 2,
      keep_tags: keepTags,
      start_num: Number(startNum) || 1,
      step: Math.max(1, Number(step) || 1),
      template: mode === 'episode' ? episodeTpl : seqTpl,
    }),
    [
      mode,
      find,
      replace,
      useRegex,
      caseSensitive,
      includeExt,
      prefix,
      suffix,
      trimStart,
      trimEnd,
      title,
      season,
      epOffset,
      epPad,
      keepTags,
      episodeTpl,
      startNum,
      step,
      seqTpl,
    ]
  );

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(async () => {
      setLoading(true);
      setPreviewErr('');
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
        if (!cancelled) setRows(res);
      } catch (e: any) {
        if (!cancelled) setPreviewErr(e.message || '预览失败');
      } finally {
        if (!cancelled) setLoading(false);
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
    setExecuting(true);
    try {
      const res = await api.fmBatchRenameExecute({
        medium,
        drive_id: driveId,
        items: rows,
      });
      if (res.failed > 0) {
        notify('error', `重命名完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`);
      } else {
        notify('success', `已批量重命名 ${res.succeeded} 个项目`);
      }
      onDone();
      onClose();
    } catch (e: any) {
      notify('error', e.message || '批量重命名失败');
    } finally {
      setExecuting(false);
    }
  };

  return (
    <Modal
      title={`智能批量重命名（已选 ${items.length} 项 · ${medium === 'gdrive' ? 'Google Drive' : '本地文件'}）`}
      widthCls="max-w-4xl"
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-slate-500 dark:text-zinc-400">
            {conflictCount > 0 ? (
              <span className="text-red-600 dark:text-red-400 font-medium">
                发现 {conflictCount} 处名称冲突，请调整规则后再执行
              </span>
            ) : (
              <span>
                将修改 <strong className="text-slate-800 dark:text-zinc-100">{changedCount}</strong> / {rows.length} 项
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
              disabled={executing || loading || conflictCount > 0 || changedCount === 0 || Boolean(previewErr)}
              className={btnPrimaryCls}
            >
              {executing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Wand2 className="h-3.5 w-3.5" />}
              执行重命名 ({changedCount})
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        <UnderlineTabs
          active={mode}
          onChange={setMode}
          tabs={[
            { key: 'episode', label: '剧集智能格式化' },
            { key: 'replace', label: '查找替换 / 正则' },
            { key: 'affix', label: '前后缀与裁剪' },
            { key: 'sequence', label: '序号重排' },
          ]}
        />

        {mode === 'episode' && (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div className="sm:col-span-2">
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                剧名（留空自动提取）
              </label>
              <input
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="例如：葬送的芙莉莲"
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">季号 (S)</label>
              <input
                type="number"
                min={0}
                value={season}
                onChange={(e) => setSeason(e.target.value)}
                placeholder="自动"
                className={inputCls}
              />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">集数偏移</label>
                <input
                  type="number"
                  value={epOffset}
                  onChange={(e) => setEpOffset(Number(e.target.value))}
                  className={inputCls}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">补零位数</label>
                <input
                  type="number"
                  min={1}
                  max={4}
                  value={epPad}
                  onChange={(e) => setEpPad(Number(e.target.value))}
                  className={inputCls}
                />
              </div>
            </div>
            <div className="sm:col-span-3">
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                输出模板（支持 {'{title}'} {'{season}'} {'{ep}'} {'{tags}'} {'{ext}'}）
              </label>
              <input value={episodeTpl} onChange={(e) => setEpisodeTpl(e.target.value)} className={inputCls} />
            </div>
            <div className="flex items-end pb-1.5">
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={keepTags}
                  onChange={(e) => setKeepTags(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                保留尾部分辨率/字幕标签
              </label>
            </div>
          </div>
        )}

        {mode === 'replace' && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">查找内容</label>
              <input
                value={find}
                onChange={(e) => setFind(e.target.value)}
                placeholder={useRegex ? '正则表达式，如 \\[.*?\\]' : '需要替换的文本'}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">替换为</label>
              <input
                value={replace}
                onChange={(e) => setReplace(e.target.value)}
                placeholder={useRegex ? '支持 $1 $2 分组引用' : '留空表示删除'}
                className={inputCls}
              />
            </div>
            <div className="sm:col-span-2 flex flex-wrap items-center gap-5 pt-1">
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={useRegex}
                  onChange={(e) => setUseRegex(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                启用正则表达式
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={caseSensitive}
                  onChange={(e) => setCaseSensitive(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                区分大小写
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={includeExt}
                  onChange={(e) => setIncludeExt(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                同时匹配扩展名
              </label>
            </div>
          </div>
        )}

        {mode === 'affix' && (
          <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">添加前缀</label>
              <input value={prefix} onChange={(e) => setPrefix(e.target.value)} className={inputCls} />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">添加后缀（扩展名前）</label>
              <input value={suffix} onChange={(e) => setSuffix(e.target.value)} className={inputCls} />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">裁去开头字符数</label>
              <input
                type="number"
                min={0}
                value={trimStart}
                onChange={(e) => setTrimStart(Number(e.target.value))}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">裁去末尾字符数</label>
              <input
                type="number"
                min={0}
                value={trimEnd}
                onChange={(e) => setTrimEnd(Number(e.target.value))}
                className={inputCls}
              />
            </div>
          </div>
        )}

        {mode === 'sequence' && (
          <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-slate-50 dark:bg-zinc-900/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">名称前缀 ({'{title}'})</label>
              <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="留空保留原名" className={inputCls} />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">起始序号</label>
              <input type="number" min={0} value={startNum} onChange={(e) => setStartNum(Number(e.target.value))} className={inputCls} />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">步长</label>
                <input type="number" min={1} value={step} onChange={(e) => setStep(Number(e.target.value))} className={inputCls} />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">补零</label>
                <input type="number" min={1} max={5} value={epPad} onChange={(e) => setEpPad(Number(e.target.value))} className={inputCls} />
              </div>
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">模板</label>
              <input value={seqTpl} onChange={(e) => setSeqTpl(e.target.value)} className={inputCls} />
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
                <div className="truncate font-mono text-slate-600 dark:text-zinc-400" title={r.old_name}>
                  {r.old_name}
                </div>
                <ArrowRight className="h-3.5 w-3.5 text-slate-400 shrink-0" />
                <div className="min-w-0">
                  <div
                    className={`truncate font-mono ${
                      r.conflict
                        ? 'text-red-600 dark:text-red-400 font-semibold'
                        : r.changed
                          ? 'text-blue-700 dark:text-blue-300 font-medium'
                          : 'text-slate-400 dark:text-zinc-500'
                    }`}
                    title={r.new_name}
                  >
                    {r.new_name}
                  </div>
                  {r.conflict && (
                    <div className="text-[11px] text-red-600 dark:text-red-400 mt-0.5">{r.conflict}</div>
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

// ============================================================================
// 2. Online Preview & Edit Modal (.strm / .nfo / subtitles / images)
// ============================================================================

export function PreviewEditModal({
  medium,
  driveId,
  item,
  readOnly,
  onClose,
  onSaved,
  notify,
}: {
  medium: string;
  driveId: string;
  item: FmEntry;
  readOnly: boolean;
  onClose: () => void;
  onSaved: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [data, setData] = useState<FmPreviewResp | null>(null);
  const [content, setContent] = useState('');
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState('');

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setErr('');
    api
      .fmPreview({ medium, drive_id: driveId, item_id: item.id })
      .then((res) => {
        if (!cancelled) {
          setData(res);
          setContent(res.content);
        }
      })
      .catch((e: any) => {
        if (!cancelled) setErr(e.message || '加载预览失败');
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [medium, driveId, item.id]);

  const canSave = Boolean(data?.editable && !readOnly && content !== data.content);

  const handleSave = async () => {
    if (!data?.editable || readOnly) return;
    setSaving(true);
    try {
      await api.fmSaveContent({
        medium,
        drive_id: driveId,
        item_id: item.id,
        content,
      });
      notify('success', `已保存 ${item.name}`);
      onSaved();
      onClose();
    } catch (e: any) {
      notify('error', e.message || '保存失败');
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title={`文件预览 · ${item.name}`}
      widthCls="max-w-3xl"
      onClose={() => !saving && onClose()}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <span className="text-xs font-mono text-slate-400 truncate">{data?.path || item.path}</span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} disabled={saving} className={btnSecondaryCls}>
              关闭
            </button>
            {data?.editable && !readOnly && (
              <button
                type="button"
                onClick={() => void handleSave()}
                disabled={saving || !canSave}
                className={btnPrimaryCls}
              >
                {saving ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Save className="h-3.5 w-3.5" />}
                保存修改
              </button>
            )}
          </div>
        </div>
      }
    >
      {loading ? (
        <div className="py-16 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
          <Loader2 className="h-5 w-5 animate-spin text-blue-500" />
          <span>正在加载文件内容...</span>
        </div>
      ) : err ? (
        <div className="rounded-md border border-red-200 dark:border-red-900/60 bg-red-50 dark:bg-red-950/40 p-4 text-xs text-red-600 dark:text-red-300">
          {err}
        </div>
      ) : data?.preview_kind === 'image' ? (
        <div className="flex flex-col items-center gap-3">
          <div className="w-full rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-100/70 dark:bg-zinc-950/60 p-3 flex items-center justify-center min-h-[260px]">
            <img
              src={api.fmRawUrl({ medium, drive_id: driveId, item_id: item.id })}
              alt={data.name}
              className="max-h-[60vh] max-w-full rounded object-contain shadow-sm"
            />
          </div>
          <div className="flex items-center gap-3 text-xs text-slate-500">
            <ImageIcon className="h-3.5 w-3.5" />
            <span>{data.ext.toUpperCase().replace('.', '')} 图片</span>
            <span>大小：{formatBytes(data.size)}</span>
          </div>
        </div>
      ) : data?.preview_kind === 'text' ? (
        <div className="space-y-3">
          {data.ext === '.strm' && (
            <div
              className={`flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs ${
                data.strm_target_exists === true
                  ? 'border-emerald-200 dark:border-emerald-900/60 bg-emerald-50/70 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
                  : data.strm_target_exists === false
                    ? 'border-amber-200 dark:border-amber-900/60 bg-amber-50/70 dark:bg-amber-950/30 text-amber-700 dark:text-amber-300'
                    : 'border-slate-200 dark:border-zinc-800 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
              }`}
            >
              <div className="flex items-center gap-2 min-w-0">
                {data.strm_target_exists === true ? (
                  <CheckCircle2 className="h-4 w-4 shrink-0" />
                ) : (
                  <FileCode2 className="h-4 w-4 shrink-0" />
                )}
                <span className="truncate">{data.strm_target_note || 'STRM 媒体索引文件'}</span>
              </div>
              <span className="font-mono text-[11px] shrink-0">{formatBytes(data.size)}</span>
            </div>
          )}
          <textarea
            value={content}
            readOnly={!data.editable || readOnly}
            onChange={(e) => setContent(e.target.value)}
            rows={data.ext === '.strm' ? 6 : 16}
            spellCheck={false}
            className={`${textareaCls} font-mono text-xs leading-relaxed`}
          />
          {readOnly && data.editable && (
            <div className="text-[11px] text-amber-600 dark:text-amber-400">
              当前网盘账号处于只读保护状态，仅支持查看。
            </div>
          )}
        </div>
      ) : (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50 dark:bg-zinc-900/50 p-6 text-center space-y-2">
          <FileText className="h-8 w-8 mx-auto text-slate-400" />
          <div className="text-sm font-medium text-slate-800 dark:text-zinc-200">{data?.name}</div>
          <div className="text-xs text-slate-500">
            类型：{data?.ext || '未知'} · 大小：{formatBytes(data?.size || 0)}
          </div>
          <div className="text-xs text-slate-400">该文件为二进制格式，暂不支持在线文本编辑。</div>
        </div>
      )}
    </Modal>
  );
}

// ============================================================================
// 3. Target Directory Picker Modal (Copy / Move across Local & Google Drive)
// ============================================================================

export function TargetDirPickerModal({
  action,
  itemCount,
  media,
  initialMediumId,
  onClose,
  onConfirm,
}: {
  action: 'copy' | 'move';
  itemCount: number;
  media: FmStorageMedium[];
  initialMediumId?: string;
  onClose: () => void;
  onConfirm: (target: { medium: string; drive_id: string; path: string; folder_id: string }) => Promise<void>;
}) {
  const writableMedia = useMemo(() => media.filter((m) => !m.read_only), [media]);
  const [selectedMediumId, setSelectedMediumId] = useState(
    () =>
      writableMedia.find((m) => m.id === initialMediumId)?.id ||
      writableMedia[0]?.id ||
      media[0]?.id ||
      ''
  );
  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0],
    [media, selectedMediumId]
  );

  const [listing, setListing] = useState<FmListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [err, setErr] = useState('');

  const loadDir = async (m: FmStorageMedium, path?: string, folderId?: string) => {
    setLoading(true);
    setErr('');
    try {
      const res = await api.fmList({
        medium: m.medium,
        drive_id: m.drive_id,
        path: m.medium === 'local' ? path || m.root_path : '',
        folder_id: m.medium === 'gdrive' ? folderId || '' : '',
      });
      setListing(res);
    } catch (e: any) {
      setErr(e.message || '加载目标目录失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (activeMedium) {
      void loadDir(activeMedium);
    }
  }, [activeMedium?.id]);

  const dirs = (listing?.entries || []).filter((e) => e.is_dir);

  const handleConfirm = async () => {
    if (!activeMedium || !listing) return;
    setSubmitting(true);
    try {
      await onConfirm({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        path: listing.current_path,
        folder_id: listing.current_id,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      title={`${action === 'move' ? '移动' : '复制'} ${itemCount} 个项目到目标位置`}
      widthCls="max-w-2xl"
      onClose={() => !submitting && onClose()}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div className="text-xs font-mono text-slate-500 truncate">
            目标：{listing?.current_path || '-'}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} disabled={submitting} className={btnSecondaryCls}>
              取消
            </button>
            <button
              type="button"
              disabled={submitting || !listing || activeMedium?.read_only}
              onClick={() => void handleConfirm()}
              className={btnPrimaryCls}
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              确定{action === 'move' ? '移动' : '复制'}到此目录
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3">
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">目标存储介质</label>
          <select
            value={selectedMediumId}
            onChange={(e) => setSelectedMediumId(e.target.value)}
            className={selectCls}
          >
            {media.map((m) => (
              <option key={m.id} value={m.id} disabled={m.read_only}>
                {m.medium === 'gdrive' ? '[网盘] ' : '[本地] '}
                {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
              </option>
            ))}
          </select>
        </div>

        {listing && (
          <div className="flex flex-wrap items-center gap-1 rounded-md bg-slate-50 dark:bg-zinc-900/70 border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs">
            {listing.breadcrumbs.map((b, i) => (
              <React.Fragment key={`${b.id}-${i}`}>
                {i > 0 && <ChevronRight className="h-3 w-3 text-slate-400" />}
                <button
                  type="button"
                  onClick={() => activeMedium && void loadDir(activeMedium, b.path, b.id)}
                  className="hover:text-blue-600 dark:hover:text-blue-400 font-medium text-slate-700 dark:text-zinc-300"
                >
                  {b.name}
                </button>
              </React.Fragment>
            ))}
          </div>
        )}

        {err && <div className="text-xs text-red-600 dark:text-red-400">{err}</div>}

        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-64 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
          {loading ? (
            <div className="py-10 text-center text-xs text-slate-400">加载目录中...</div>
          ) : dirs.length === 0 ? (
            <div className="py-10 text-center text-xs text-slate-400">当前目录下没有子文件夹，可直接放到这里</div>
          ) : (
            dirs.map((d) => (
              <button
                key={d.id}
                type="button"
                onClick={() => activeMedium && void loadDir(activeMedium, d.path, d.id)}
                className="w-full flex items-center justify-between px-3.5 py-2.5 text-left text-xs hover:bg-slate-50 dark:hover:bg-zinc-800/70 transition-colors"
              >
                <span className="flex items-center gap-2 min-w-0">
                  <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                  <span className="truncate font-medium text-slate-800 dark:text-zinc-200">{d.name}</span>
                </span>
                <ChevronRight className="h-3.5 w-3.5 text-slate-400 shrink-0" />
              </button>
            ))
          )}
        </div>
      </div>
    </Modal>
  );
}

// ============================================================================
// 4. Full Cloud-to-Local Sync Modal (Presets + Metadata Policies + Dry-Run)
// ============================================================================

type SyncPresetKey = 'task' | 'standard' | 'strm_only' | 'force_overwrite';

export function SyncCloudModal({
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onClose,
  onDone,
  notify,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const initialTask = driveTasks[0] || null;

  const [preset, setPreset] = useState<SyncPresetKey>(initialTask ? 'task' : 'standard');
  const [taskId, setTaskId] = useState(initialTask?.id || '');
  const [outputDir, setOutputDir] = useState(
    initialTask ? '' : defaultOutputDir || '/Media/strm'
  );
  // Leave blank when bound to a sync task so backend resolves the exact mapping mount root
  const [localMountRoot, setLocalMountRoot] = useState('');

  // STRM parameters
  const [strmMode, setStrmMode] = useState<StrmMode>(initialTask?.strm_mode || 'local');
  const [cloudLinkType, setCloudLinkType] = useState<CloudLinkType>(
    initialTask?.cloud_link_type || 'cd2'
  );
  const [cloudBaseUrl, setCloudBaseUrl] = useState(initialTask?.cloud_base_url || '');
  const [cloudUrlSuffix, setCloudUrlSuffix] = useState(initialTask?.cloud_url_suffix || '');
  const [strmStripPrefix, setStrmStripPrefix] = useState(initialTask?.strm_strip_prefix || '');
  const [strmExts, setStrmExts] = useState(
    initialTask?.strm_exts || '.mkv,.mp4,.avi,.ts,.m2ts,.iso,.mov,.wmv,.flv,.rmvb,.webm'
  );
  const [minVideoSizeMb, setMinVideoSizeMb] = useState<number>(
    initialTask?.min_video_size_mb ?? 5
  );
  const [excludeKeywords, setExcludeKeywords] = useState(initialTask?.exclude_keywords || '');
  const [skipBdmv, setSkipBdmv] = useState<boolean>(initialTask?.skip_bdmv_fragments ?? true);
  const [forceOverwriteStrm, setForceOverwriteStrm] = useState<boolean>(
    initialTask?.force_overwrite_strm ?? false
  );

  // Metadata strategy
  const [downloadMeta, setDownloadMeta] = useState<boolean>(
    initialTask ? initialTask.download_missing_meta : true
  );
  const [metaSource, setMetaSource] = useState<MetaDownloadSource>(
    initialTask?.meta_download_source || 'drive_api'
  );
  const [metaExts, setMetaExts] = useState(
    initialTask?.meta_exts || '.nfo,.jpg,.jpeg,.png,.webp,.tbn,.ass,.srt,.ssa,.sup,.sub,.vtt'
  );
  const [conflictPolicy, setConflictPolicy] = useState<MetaConflictPolicy>(
    initialTask?.conflict_policy || 'keep_local'
  );
  const [uploadWhitelist, setUploadWhitelist] = useState(
    initialTask?.upload_meta_whitelist || '.nfo,.jpg,.jpeg,.png,.ass,.srt'
  );
  const [concurrency, setConcurrency] = useState<number>(initialTask?.num_threads ?? 0);

  // Downstream notifications
  const [notifyEmby, setNotifyEmby] = useState(true);
  const [notifyRclone, setNotifyRclone] = useState(false);

  const [showAdvanced, setShowAdvanced] = useState(false);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<FmSyncSelectedResp | null>(null);

  const loadFromTask = (t: SyncTask) => {
    setLocalMountRoot('');
    setStrmMode(t.strm_mode);
    setCloudLinkType(t.cloud_link_type);
    setCloudBaseUrl(t.cloud_base_url || '');
    setCloudUrlSuffix(t.cloud_url_suffix || '');
    setStrmStripPrefix(t.strm_strip_prefix || '');
    setStrmExts(t.strm_exts || '');
    setMinVideoSizeMb(t.min_video_size_mb ?? 0);
    setExcludeKeywords(t.exclude_keywords || '');
    setSkipBdmv(Boolean(t.skip_bdmv_fragments));
    setForceOverwriteStrm(Boolean(t.force_overwrite_strm));
    setDownloadMeta(Boolean(t.download_missing_meta));
    setMetaSource(t.meta_download_source);
    setMetaExts(t.meta_exts || '');
    setConflictPolicy(t.conflict_policy);
    setUploadWhitelist(t.upload_meta_whitelist || '');
    setConcurrency(t.num_threads ?? 0);
  };

  const applyPreset = (key: SyncPresetKey) => {
    setPreset(key);
    setResult(null);
    if (key === 'task') {
      const t = driveTasks.find((x) => x.id === taskId) || driveTasks[0];
      if (t) {
        setTaskId(t.id);
        loadFromTask(t);
        setNotifyEmby(true);
        setNotifyRclone(false);
      }
    } else if (key === 'standard') {
      setDownloadMeta(true);
      setConflictPolicy('keep_local');
      setForceOverwriteStrm(false);
      setNotifyEmby(true);
      setNotifyRclone(false);
    } else if (key === 'strm_only') {
      setDownloadMeta(false);
      setForceOverwriteStrm(false);
      setNotifyEmby(true);
      setNotifyRclone(false);
    } else if (key === 'force_overwrite') {
      setDownloadMeta(true);
      setConflictPolicy('cloud_overwrite');
      setForceOverwriteStrm(true);
      setNotifyEmby(true);
      setNotifyRclone(true);
    }
  };

  const handleTaskSelect = (nextId: string) => {
    setTaskId(nextId);
    setResult(null);
    const found = driveTasks.find((t) => t.id === nextId);
    if (found) {
      loadFromTask(found);
      setPreset('task');
    }
  };

  const runSync = async (dryRun: boolean) => {
    setRunning(true);
    try {
      const res = await api.fmSync({
        drive_id: driveId,
        item_ids: selectedItems.map((i) => i.id),
        task_id: taskId,
        output_dir: outputDir.trim(),
        local_mount_root: localMountRoot.trim() || undefined,
        dry_run: dryRun,
        strm_mode: strmMode,
        cloud_link_type: cloudLinkType,
        cloud_base_url: cloudBaseUrl.trim(),
        cloud_url_suffix: cloudUrlSuffix.trim(),
        strm_strip_prefix: strmStripPrefix.trim(),
        strm_exts: strmExts.trim(),
        min_video_size_mb: Number(minVideoSizeMb) || 0,
        exclude_keywords: excludeKeywords.trim(),
        skip_bdmv_fragments: skipBdmv,
        force_overwrite_strm: forceOverwriteStrm,
        download_missing_meta: downloadMeta,
        meta_download_source: metaSource,
        meta_exts: metaExts.trim(),
        conflict_policy: conflictPolicy,
        upload_meta_whitelist: uploadWhitelist.trim(),
        notify_emby: notifyEmby,
        notify_rclone: notifyRclone,
        concurrency: Math.max(1, Number(concurrency) || 1),
      });
      setResult(res);
      if (dryRun) {
        notify(
          'info',
          `预演完成：预计 STRM +${res.strm_created}/~${res.strm_updated}，元数据 ↓${res.meta_downloaded}/↑${res.meta_uploaded}`
        );
      } else {
        if (res.failed > 0) {
          notify('error', `同步完成（存在失败）：成功 ${res.succeeded}，失败 ${res.failed}`);
        } else {
          notify(
            'success',
            `同步完成：STRM +${res.strm_created}/~${res.strm_updated}，元数据 ↓${res.meta_downloaded}/↑${res.meta_uploaded}`
          );
        }
        onDone?.();
      }
    } catch (e: any) {
      notify('error', e.message || '同步失败');
    } finally {
      setRunning(false);
    }
  };

  const presetCards: { key: SyncPresetKey; title: string; desc: string; disabled?: boolean }[] = [
    {
      key: 'task',
      title: '复用任务配置',
      desc: driveTasks.length > 0 ? '加载所选同步任务的完整参数' : '当前网盘暂无同步任务',
      disabled: driveTasks.length === 0,
    },
    {
      key: 'standard',
      title: '标准媒体库',
      desc: 'STRM + 补全缺失元数据（冲突保留本地）',
    },
    {
      key: 'strm_only',
      title: '仅同步 STRM',
      desc: '跳过元数据，极速生成/更新 STRM',
    },
    {
      key: 'force_overwrite',
      title: '云端覆盖强刷',
      desc: '覆盖 STRM 与本地元数据，并刷 Rclone/Emby',
    },
  ];

  return (
    <Modal
      title={`同步到本地（已选 ${selectedItems.length} 项）`}
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-slate-500 dark:text-zinc-400">
            可先点「预演」核对将生成的 STRM 与元数据变动，再执行落盘。
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {running ? '后台运行并关闭' : '关闭'}
            </button>
            <button
              type="button"
              disabled={running || (!taskId && !outputDir.trim())}
              onClick={() => void runSync(true)}
              className={btnSecondaryCls}
            >
              {running ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Play className="h-3.5 w-3.5" />}
              先预演 (Dry-Run)
            </button>
            <button
              type="button"
              disabled={running || (!taskId && !outputDir.trim())}
              onClick={() => void runSync(false)}
              className={btnPrimaryCls}
            >
              {running ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <FolderSync className="h-3.5 w-3.5" />
              )}
              开始同步
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        {/* Preset Selector */}
        <div>
          <div className="text-xs font-medium text-slate-600 dark:text-zinc-400 mb-2">
            快速选择同步预设（下方所有参数均可继续微调）
          </div>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-2">
            {presetCards.map((p) => {
              const active = preset === p.key;
              return (
                <button
                  key={p.key}
                  type="button"
                  disabled={p.disabled}
                  onClick={() => applyPreset(p.key)}
                  className={`rounded-lg border p-2.5 text-left transition-all disabled:opacity-40 disabled:cursor-not-allowed ${
                    active
                      ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/35 ring-1 ring-blue-500/30'
                      : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 hover:border-slate-300 dark:hover:border-zinc-700'
                  }`}
                >
                  <div
                    className={`text-xs font-semibold ${
                      active ? 'text-blue-700 dark:text-blue-300' : 'text-slate-800 dark:text-zinc-200'
                    }`}
                  >
                    {p.title}
                  </div>
                  <div className="text-[11px] text-slate-500 dark:text-zinc-400 mt-0.5 leading-snug">
                    {p.desc}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Target & Task Scope */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3.5">
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              关联同步任务
            </label>
            <select value={taskId} onChange={(e) => handleTaskSelect(e.target.value)} className={selectCls}>
              <option value="">-- 不关联任务，使用自定义参数 --</option>
              {driveTasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name} → {t.strm_output_dir}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              生成到哪个本地目录{taskId ? '（留空沿用任务输出目录）' : '（必填）'}
            </label>
            <input
              value={outputDir}
              onChange={(e) => setOutputDir(e.target.value)}
              placeholder={taskId ? '留空自动写入任务输出目录，填路径则改输出到该处' : '/Media/strm/自定义目录'}
              className={`${inputCls} font-mono`}
            />
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              写入 .strm 内的挂载路径前缀{taskId ? '（留空自动按任务映射计算）' : ''}
            </label>
            <input
              value={localMountRoot}
              onChange={(e) => setLocalMountRoot(e.target.value)}
              placeholder={
                taskId
                  ? '留空沿用任务映射路径（如 /Media/cloud/pilipili2/pilipili/动漫）'
                  : '/Media/cloud/pilipili2'
              }
              className={`${inputCls} font-mono`}
            />
          </div>
          <div className="flex flex-wrap items-end gap-4 pb-1.5">
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={notifyEmby}
                onChange={(e) => setNotifyEmby(e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Emby
            </label>
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={notifyRclone}
                onChange={(e) => setNotifyRclone(e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Rclone
            </label>
          </div>
        </div>

        {/* Metadata Handling Strategy */}
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-xs font-semibold text-slate-800 dark:text-zinc-200">
              元数据处理策略（NFO / 海报 / 字幕）
            </div>
            <label className="inline-flex items-center gap-2 text-xs font-medium text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={downloadMeta}
                onChange={(e) => setDownloadMeta(e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              启用元数据同步
            </label>
          </div>

          {downloadMeta && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  本地与云端冲突策略
                </label>
                <select
                  value={conflictPolicy}
                  onChange={(e) => setConflictPolicy(e.target.value as MetaConflictPolicy)}
                  className={selectCls}
                >
                  <option value="keep_local">保留本地（仅补全本地缺失项）</option>
                  <option value="cloud_overwrite">云端覆盖本地（以网盘最新版本为准）</option>
                  <option value="newer_wins">按修改时间较新者胜出</option>
                  <option value="local_upload">本地覆盖回传云端（需账号非只读）</option>
                </select>
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据下载来源
                </label>
                <select
                  value={metaSource}
                  onChange={(e) => setMetaSource(e.target.value as MetaDownloadSource)}
                  className={selectCls}
                >
                  <option value="drive_api">Google Drive API 直下（支持多 SA 并发）</option>
                  <option value="local_mount">本地挂载目录拷贝（省 API 配额）</option>
                </select>
              </div>
              {metaSource === 'drive_api' && (
                <div className="sm:col-span-2">
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    元数据 API 并发数
                  </label>
                  <div className="flex flex-wrap items-center gap-2.5">
                    <input
                      type="number"
                      min={1}
                      value={concurrency}
                      onChange={(e) => setConcurrency(Math.max(1, Number(e.target.value) || 1))}
                      className={`${inputCls} w-28 font-mono text-xs`}
                    />
                    <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                      自动调度绑定 SA 号池并发拉取
                    </span>
                  </div>
                </div>
              )}
              <div className={conflictPolicy === 'local_upload' || conflictPolicy === 'newer_wins' ? '' : 'sm:col-span-2'}>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据扩展名
                </label>
                <input
                  value={metaExts}
                  onChange={(e) => setMetaExts(e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              {(conflictPolicy === 'local_upload' || conflictPolicy === 'newer_wins') && (
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    允许回传云端白名单
                  </label>
                  <input
                    value={uploadWhitelist}
                    onChange={(e) => setUploadWhitelist(e.target.value)}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </div>
              )}
            </div>
          )}
        </div>

        {/* Collapsible Advanced STRM & Filter Options */}
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 overflow-hidden">
          <button
            type="button"
            onClick={() => setShowAdvanced((v) => !v)}
            className="w-full flex items-center justify-between px-3.5 py-2.5 bg-slate-50/70 dark:bg-zinc-900/70 text-xs font-medium text-slate-700 dark:text-zinc-300 hover:bg-slate-100/70 dark:hover:bg-zinc-800/70 transition-colors"
          >
            <span className="inline-flex items-center gap-1.5">
              <SlidersHorizontal className="h-3.5 w-3.5 text-slate-500" />
              高级 STRM 与过滤参数（模式、链接格式、扩展名、最小体积、排除词）
            </span>
            {showAdvanced ? <ChevronDown className="h-4 w-4" /> : <ChevronRight className="h-4 w-4" />}
          </button>

          {showAdvanced && (
            <div className="p-3.5 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 border-t border-slate-200/80 dark:border-zinc-800">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">STRM 模式</label>
                <select
                  value={strmMode}
                  onChange={(e) => setStrmMode(e.target.value as StrmMode)}
                  className={selectCls}
                >
                  <option value="local">本地挂载路径 (local)</option>
                  <option value="cloud">云端直链 URL (cloud)</option>
                </select>
              </div>
              {strmMode === 'cloud' && (
                <>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      直链格式
                    </label>
                    <select
                      value={cloudLinkType}
                      onChange={(e) => setCloudLinkType(e.target.value as CloudLinkType)}
                      className={selectCls}
                    >
                      <option value="cd2">CloudDrive2</option>
                      <option value="alist">AList</option>
                      <option value="fastemby_redia">FastEmby / Redia</option>
                      <option value="custom">自定义</option>
                    </select>
                  </div>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      直链基础 URL
                    </label>
                    <input
                      value={cloudBaseUrl}
                      onChange={(e) => setCloudBaseUrl(e.target.value)}
                      placeholder="http://127.0.0.1:19798/static/..."
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </div>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      URL 后缀参数
                    </label>
                    <input
                      value={cloudUrlSuffix}
                      onChange={(e) => setCloudUrlSuffix(e.target.value)}
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </div>
                </>
              )}
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  最小视频体积 (MB)
                </label>
                <input
                  type="number"
                  min={0}
                  value={minVideoSizeMb}
                  onChange={(e) => setMinVideoSizeMb(Number(e.target.value))}
                  className={inputCls}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  路径剥离前缀
                </label>
                <input
                  value={strmStripPrefix}
                  onChange={(e) => setStrmStripPrefix(e.target.value)}
                  placeholder="选填"
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div className="sm:col-span-2">
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  视频扩展名
                </label>
                <input
                  value={strmExts}
                  onChange={(e) => setStrmExts(e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  排除关键词（逗号分隔）
                </label>
                <input
                  value={excludeKeywords}
                  onChange={(e) => setExcludeKeywords(e.target.value)}
                  placeholder="sample,trailer"
                  className={inputCls}
                />
              </div>
              <div className="sm:col-span-2 lg:col-span-3 flex flex-wrap items-center gap-5 pt-1">
                <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={forceOverwriteStrm}
                    onChange={(e) => setForceOverwriteStrm(e.target.checked)}
                    className="rounded border-slate-300 text-blue-600"
                  />
                  强制覆盖已存在的同名 STRM
                </label>
                <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={skipBdmv}
                    onChange={(e) => setSkipBdmv(e.target.checked)}
                    className="rounded border-slate-300 text-blue-600"
                  />
                  跳过 BDMV / DVD 碎片文件
                </label>
              </div>
            </div>
          )}
        </div>

        {/* Dry-Run / Execution Result Report */}
        {result && (
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 overflow-hidden">
            <div
              className={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-xs font-medium border-b border-slate-200 dark:border-zinc-800 ${
                result.dry_run
                  ? 'bg-blue-50/70 dark:bg-blue-950/30 text-blue-700 dark:text-blue-300'
                  : 'bg-emerald-50/70 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
              }`}
            >
              <span>
                {result.dry_run ? '预演结果（未写入磁盘）' : '同步执行完成'} · 目标：{result.output_dir}
              </span>
              <span className="font-mono">
                STRM +{result.strm_created}/~{result.strm_updated} · 元数据 ↓{result.meta_downloaded}/↑
                {result.meta_uploaded} · 跳过 {result.skipped}
                {result.failed > 0 ? ` · 失败 ${result.failed}` : ''}
              </span>
            </div>
            {(result.messages.length > 0 || result.errors.length > 0) && (
              <div className="max-h-40 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/70 text-[11px] font-mono">
                {result.errors.map((err, i) => (
                  <div key={`e-${i}`} className="px-3.5 py-1.5 text-red-600 dark:text-red-400 bg-red-50/40 dark:bg-red-950/20">
                    [失败] {err}
                  </div>
                ))}
                {result.messages.map((m, i) => {
                  const [line1, line2] = m.split('\n');
                  return (
                    <div key={`m-${i}`} className="px-3.5 py-1.5 space-y-0.5">
                      <div className="text-slate-700 dark:text-zinc-200 break-all">{line1}</div>
                      {line2 && (
                        <div className="text-emerald-600/90 dark:text-emerald-400/85 pl-3 break-all">
                          {line2}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
    </Modal>
  );
}

// ============================================================================
// 5. Cloud <-> Local STRM Compare Modal
// ============================================================================

export function CompareStrmModal({
  driveId,
  folderId,
  cloudPath,
  tasks,
  onClose,
  notify,
}: {
  driveId: string;
  folderId: string;
  cloudPath: string;
  tasks: SyncTask[];
  onClose: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const confirmDialog = useConfirm();
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const [taskId, setTaskId] = useState(driveTasks[0]?.id || '');
  const [localDir, setLocalDir] = useState(driveTasks[0]?.strm_output_dir || '');
  const [result, setResult] = useState<FmCompareStrmResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [fixing, setFixing] = useState(false);
  const [tab, setTab] = useState<'missing' | 'orphan'>('missing');

  const runCompare = async () => {
    setLoading(true);
    try {
      const res = await api.fmCompareStrm({
        drive_id: driveId,
        folder_id: folderId,
        task_id: taskId,
        local_strm_dir: localDir.trim(),
      });
      setResult(res);
    } catch (e: any) {
      notify('error', e.message || '对照失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (taskId || localDir.trim()) {
      void runCompare();
    }
  }, []);

  const handleGenerateMissing = async () => {
    if (!result || result.missing_local.length === 0) return;
    setFixing(true);
    try {
      const res = await api.fmSync({
        drive_id: driveId,
        item_ids: result.missing_local.map((m) => m.node_id),
        task_id: taskId,
        output_dir: localDir.trim() || result.local_strm_dir,
        force_overwrite_strm: false,
        download_missing_meta: false,
        notify_emby: true,
      });
      notify('success', `已补生成 ${res.succeeded} 个缺失 STRM`);
      await runCompare();
    } catch (e: any) {
      notify('error', e.message || '补生成失败');
    } finally {
      setFixing(false);
    }
  };

  const handleDeleteOrphans = async () => {
    if (!result || result.orphan_local.length === 0) return;
    if (
      !(await confirmDialog({
        title: '清理孤儿 STRM',
        message: `确定删除本地多余的 ${result.orphan_local.length} 个孤儿 STRM 文件吗？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    setFixing(true);
    try {
      const res = await api.fmDelete({
        medium: 'local',
        item_ids: result.orphan_local.map((o) => o.local_path),
      });
      notify('success', `已清理 ${res.succeeded} 个孤儿 STRM`);
      await runCompare();
    } catch (e: any) {
      notify('error', e.message || '清理失败');
    } finally {
      setFixing(false);
    }
  };

  return (
    <Modal
      title={`网盘 ↔ 本地 STRM 对照 · ${cloudPath}`}
      widthCls="max-w-4xl"
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          {fixing ? '后台运行并关闭' : '关闭'}
        </button>
      }
    >
      <div className="space-y-4">
        <div className="grid grid-cols-1 sm:grid-cols-[1fr_1fr_auto] gap-2.5 items-end">
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">关联同步任务</label>
            <select
              value={taskId}
              onChange={(e) => {
                const nextId = e.target.value;
                setTaskId(nextId);
                const found = driveTasks.find((t) => t.id === nextId);
                if (found) setLocalDir(found.strm_output_dir);
              }}
              className={selectCls}
            >
              <option value="">-- 手动指定本地目录 --</option>
              {driveTasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">本地 STRM 目录</label>
            <input
              value={localDir}
              onChange={(e) => setLocalDir(e.target.value)}
              placeholder="/Media/strm/..."
              className={inputCls}
            />
          </div>
          <button
            type="button"
            disabled={loading || (!taskId && !localDir.trim())}
            onClick={() => void runCompare()}
            className={btnPrimaryCls}
          >
            {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
            开始对照
          </button>
        </div>

        {result && (
          <>
            <div className="grid grid-cols-3 gap-3">
              <div className="rounded-lg border border-emerald-200/80 dark:border-emerald-900/50 bg-emerald-50/50 dark:bg-emerald-950/20 px-4 py-3">
                <div className="text-xs text-slate-500 dark:text-zinc-400">已匹配正常</div>
                <div className="text-xl font-bold text-emerald-600 dark:text-emerald-400 mt-0.5">
                  {result.matched_count}
                </div>
              </div>
              <div className="rounded-lg border border-amber-200/80 dark:border-amber-900/50 bg-amber-50/50 dark:bg-amber-950/20 px-4 py-3">
                <div className="text-xs text-slate-500 dark:text-zinc-400">云端有 · 本地缺失</div>
                <div className="text-xl font-bold text-amber-600 dark:text-amber-400 mt-0.5">
                  {result.missing_local.length}
                </div>
              </div>
              <div className="rounded-lg border border-red-200/80 dark:border-red-900/50 bg-red-50/50 dark:bg-red-950/20 px-4 py-3">
                <div className="text-xs text-slate-500 dark:text-zinc-400">本地多余 · 孤儿 STRM</div>
                <div className="text-xl font-bold text-red-600 dark:text-red-400 mt-0.5">
                  {result.orphan_local.length}
                </div>
              </div>
            </div>

            <UnderlineTabs
              active={tab}
              onChange={setTab}
              tabs={[
                { key: 'missing', label: '本地缺失', count: result.missing_local.length },
                { key: 'orphan', label: '本地孤儿', count: result.orphan_local.length },
              ]}
              right={
                tab === 'missing' && result.missing_local.length > 0 ? (
                  <button
                    type="button"
                    disabled={fixing}
                    onClick={() => void handleGenerateMissing()}
                    className={btnPrimaryCls}
                  >
                    {fixing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Sparkles className="h-3.5 w-3.5" />}
                    补生成缺失 STRM
                  </button>
                ) : tab === 'orphan' && result.orphan_local.length > 0 ? (
                  <button
                    type="button"
                    disabled={fixing}
                    onClick={() => void handleDeleteOrphans()}
                    className={btnDangerCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    清理全部孤儿
                  </button>
                ) : null
              }
            />

            <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-64 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
              {tab === 'missing' ? (
                result.missing_local.length === 0 ? (
                  <div className="py-10 text-center text-xs text-slate-400">本地 STRM 完整，没有缺失项</div>
                ) : (
                  result.missing_local.map((m) => (
                    <div key={m.node_id} className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs">
                      <span className="truncate font-mono text-slate-700 dark:text-zinc-300">{m.rel_path}</span>
                      <span className="font-mono text-slate-400 shrink-0">{formatBytes(m.size)}</span>
                    </div>
                  ))
                )
              ) : result.orphan_local.length === 0 ? (
                <div className="py-10 text-center text-xs text-slate-400">没有发现孤儿 STRM 文件</div>
              ) : (
                result.orphan_local.map((o) => (
                  <div key={o.local_path} className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs">
                    <span className="truncate font-mono text-slate-700 dark:text-zinc-300">{o.rel_path}</span>
                    <span className="text-[11px] text-red-500 shrink-0">仅本地存在</span>
                  </div>
                ))
              )}
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}

// ============================================================================
// 6. Local Directory Organizer Modal (Dry-Run First)
// ============================================================================

export function LocalOrganizeModal({
  rootPath,
  onClose,
  onDone,
  notify,
}: {
  rootPath: string;
  onClose: () => void;
  onDone: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [cleanEmptyDirs, setCleanEmptyDirs] = useState(true);
  const [cleanOrphanMetas, setCleanOrphanMetas] = useState(true);
  const [cleanZeroFiles, setCleanZeroFiles] = useState(true);
  const [report, setReport] = useState<FmLocalOrganizeResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [executing, setExecuting] = useState(false);

  const runScan = async (dryRun: boolean) => {
    if (dryRun) setLoading(true);
    else setExecuting(true);
    try {
      const res = await api.fmLocalOrganize({
        root_path: rootPath,
        dry_run: dryRun,
        clean_empty_dirs: cleanEmptyDirs,
        clean_orphan_metas: cleanOrphanMetas,
        clean_zero_files: cleanZeroFiles,
      });
      setReport(res);
      if (!dryRun) {
        notify('success', `本地目录整理完成：已清理 ${res.deleted_total} 项`);
        onDone();
      }
    } catch (e: any) {
      notify('error', e.message || '目录整理失败');
    } finally {
      setLoading(false);
      setExecuting(false);
    }
  };

  useEffect(() => {
    void runScan(true);
  }, []);

  const totalFound = (report?.empty_dirs || 0) + (report?.orphan_metas || 0) + (report?.zero_files || 0);

  return (
    <Modal
      title="本地目录整理（先预演 · 再清理）"
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <span className="text-xs font-mono text-slate-500 truncate">扫描目录：{rootPath}</span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {executing ? '后台运行并关闭' : '关闭'}
            </button>
            <button
              type="button"
              disabled={loading || executing}
              onClick={() => void runScan(true)}
              className={btnSecondaryCls}
            >
              {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
              重新预演
            </button>
            <button
              type="button"
              disabled={executing || loading || !report || !report.dry_run || totalFound === 0}
              onClick={() => void runScan(false)}
              className={btnDangerCls + ' h-9 px-3.5 text-[13px]'}
            >
              {executing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Trash2 className="h-3.5 w-3.5" />}
              确认清理 ({totalFound})
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center gap-5 rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50 dark:bg-zinc-900/60 px-4 py-3">
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanEmptyDirs}
              onChange={(e) => setCleanEmptyDirs(e.target.checked)}
              className="rounded border-slate-300 text-blue-600"
            />
            清理空目录
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanOrphanMetas}
              onChange={(e) => setCleanOrphanMetas(e.target.checked)}
              className="rounded border-slate-300 text-blue-600"
            />
            清理孤儿元数据（自动保护剧根 tvshow.nfo / poster.jpg）
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanZeroFiles}
              onChange={(e) => setCleanZeroFiles(e.target.checked)}
              className="rounded border-slate-300 text-blue-600"
            />
            清理 0 字节残缺文件
          </label>
        </div>

        {report && (
          <>
            <div className="grid grid-cols-3 gap-3 text-center">
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                <div className="text-[11px] text-slate-500">空目录</div>
                <div className="text-lg font-bold text-slate-800 dark:text-zinc-100">{report.empty_dirs}</div>
              </div>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                <div className="text-[11px] text-slate-500">孤儿元数据</div>
                <div className="text-lg font-bold text-amber-600 dark:text-amber-400">{report.orphan_metas}</div>
              </div>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                <div className="text-[11px] text-slate-500">0 字节文件</div>
                <div className="text-lg font-bold text-red-600 dark:text-red-400">{report.zero_files}</div>
              </div>
            </div>

            {!report.dry_run && (
              <div className="rounded-md border border-emerald-200 dark:border-emerald-900/60 bg-emerald-50/70 dark:bg-emerald-950/30 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300">
                已实际清理 {report.deleted_total} 个项目。
              </div>
            )}

            <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-64 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
              {report.items.length === 0 ? (
                <div className="py-10 text-center text-xs text-slate-400">当前目录非常干净，没有需要清理的项</div>
              ) : (
                report.items.map((it, idx) => (
                  <div key={`${it.path}-${idx}`} className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs">
                    <span className="truncate font-mono text-slate-700 dark:text-zinc-300" title={it.path}>
                      {it.path}
                    </span>
                    <span
                      className={`rounded px-1.5 py-0.5 text-[11px] shrink-0 ${
                        it.kind === 'empty_dir'
                          ? 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300'
                          : it.kind === 'orphan_meta'
                            ? 'bg-amber-50 dark:bg-amber-950/40 text-amber-700 dark:text-amber-300'
                            : 'bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300'
                      }`}
                    >
                      {it.detail}
                    </span>
                  </div>
                ))
              )}
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}

// ============================================================================
// 7. Add Custom Local Root Modal
// ============================================================================

export function AddCustomRootModal({
  onClose,
  onAdded,
  notify,
}: {
  onClose: () => void;
  onAdded: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [name, setName] = useState('');
  const [path, setPath] = useState('/Media');
  const [saving, setSaving] = useState(false);

  const handleAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!path.trim()) return;
    setSaving(true);
    try {
      await api.fmAddRoot(name.trim(), path.trim());
      notify('success', `已添加本地目录「${name.trim() || path.trim()}」`);
      onAdded();
      onClose();
    } catch (err: any) {
      notify('error', err.message || '添加失败');
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title="添加本地常用目录"
      widthCls="max-w-md"
      onClose={() => !saving && onClose()}
      footer={
        <>
          <button type="button" onClick={onClose} disabled={saving} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={saving || !path.trim()}
            onClick={(e) => void handleAdd(e)}
            className={btnPrimaryCls}
          >
            {saving ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <FolderPlus className="h-3.5 w-3.5" />}
            添加
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void handleAdd(e)} className="space-y-3.5">
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">显示名称（选填）</label>
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="例如：下载目录 / 媒体库"
            className={inputCls}
          />
        </div>
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">容器内绝对路径</label>
          <input
            value={path}
            onChange={(e) => setPath(e.target.value)}
            placeholder="/Media 或 /data"
            className={`${inputCls} font-mono`}
          />
          <p className="mt-1.5 text-[11px] text-slate-400">
            系统目录（如 `/`、`/etc`、`/usr`）仅可浏览，禁止删除或移动。
          </p>
        </div>
      </form>
    </Modal>
  );
}
