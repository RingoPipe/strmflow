import { useEffect, useRef, useState } from 'react';
import { CheckCircle2, FileCode2, FileText, Image as ImageIcon, Loader2, Save } from 'lucide-react';
import type { FmEntry, FmPreviewResp } from '../../../types';
import { fileManagerApi } from '../../../api/filemanager';
import { Modal, btnPrimaryCls, btnSecondaryCls, textareaCls } from '../../UiPrimitives';
import { formatBytes } from '../../../utils/format';
import { getErrorMessage } from '../../../utils/error';

export function PreviewEditModal({
  open = true,
  medium,
  driveId,
  item,
  readOnly,
  onClose,
  onSaved,
  notify,
}: {
  open?: boolean;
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
  const savingRef = useRef(false);
  const [err, setErr] = useState('');

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setErr('');
    fileManagerApi
      .fmPreview({ medium, drive_id: driveId, item_id: item.id })
      .then((res) => {
        if (!cancelled) {
          setData(res);
          setContent(res.content);
        }
      })
      .catch((e: unknown) => {
        if (!cancelled) setErr(getErrorMessage(e, '加载预览失败'));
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
    if (!data?.editable || readOnly || savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    try {
      await fileManagerApi.fmSaveContent({
        medium,
        drive_id: driveId,
        item_id: item.id,
        content,
      });
      notify('success', `已保存 ${item.name}`);
      onSaved();
      onClose();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '保存失败'));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      title={`文件预览 · ${item.name}`}
      widthCls="max-w-3xl"
      dirty={canSave}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <div className="flex w-full items-center justify-between gap-2">
          <span className="text-xs font-mono text-ink-muted truncate">
            {data?.path || item.path}
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={requestClose}
              disabled={saving}
              className={btnSecondaryCls}
            >
              关闭
            </button>
            {data?.editable && !readOnly && (
              <button
                type="button"
                onClick={() => void handleSave()}
                disabled={saving || !canSave}
                className={btnPrimaryCls}
              >
                {saving ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Save className="h-3.5 w-3.5" />
                )}
                保存修改
              </button>
            )}
          </div>
        </div>
      )}
    >
      {loading ? (
        <div className="py-16 flex flex-col items-center justify-center gap-2 text-xs text-ink-muted">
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
              src={fileManagerApi.fmRawUrl({ medium, drive_id: driveId, item_id: item.id })}
              alt={data.name}
              className="max-h-[60vh] max-w-full rounded object-contain shadow-sm"
            />
          </div>
          <div className="flex items-center gap-3 text-xs text-ink-muted">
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
                    : 'border-slate-200 dark:border-zinc-800 bg-surface-subtle text-slate-600 dark:text-zinc-300'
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
            aria-label={`文件内容：${item.name}`}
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
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/50 p-6 text-center space-y-2">
          <FileText className="h-8 w-8 mx-auto text-ink-muted" />
          <div className="text-sm font-medium text-slate-800 dark:text-zinc-200">{data?.name}</div>
          <div className="text-xs text-ink-muted">
            类型：{data?.ext || '未知'} · 大小：{formatBytes(data?.size || 0)}
          </div>
          <div className="text-xs text-ink-muted">该文件为二进制格式，暂不支持在线文本编辑。</div>
        </div>
      )}
    </Modal>
  );
}
