import { useEffect, useRef, useState } from 'react';
import { CheckCircle2, FileCode2, FileText, Image as ImageIcon, Loader2, Save } from 'lucide-react';
import type { FmEntry, FmPreviewResp } from '../../../types';
import { isAbortError } from '../../../api/client';
import { fileManagerApi } from '../../../api/filemanager';
import { AlertBanner } from '../../ui/AlertBanner';
import { Modal } from '../../ui/Modal';
import { SkeletonTextBlock } from '../../ui/Status';
import { btnPrimaryCls, btnSecondaryCls, textareaCls } from '../../ui/styles';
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
  const [saveErr, setSaveErr] = useState('');

  useEffect(() => {
    const controller = new AbortController();
    setData(null);
    setContent('');
    setLoading(true);
    setErr('');
    setSaveErr('');
    fileManagerApi
      .fmPreview({ medium, drive_id: driveId, item_id: item.id }, { signal: controller.signal })
      .then((res) => {
        if (!controller.signal.aborted) {
          setData(res);
          setContent(res.content);
        }
      })
      .catch((e: unknown) => {
        if (!controller.signal.aborted && !isAbortError(e)) {
          setErr(getErrorMessage(e, '加载预览失败'));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => {
      controller.abort();
    };
  }, [medium, driveId, item.id]);

  const canSave = Boolean(data?.editable && !readOnly && content !== data.content);

  const handleSave = async () => {
    if (!data?.editable || readOnly || savingRef.current) return;
    savingRef.current = true;
    setSaveErr('');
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
      const msg = getErrorMessage(e, '保存失败');
      setSaveErr(msg);
      notify('error', msg);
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
      error={saveErr || undefined}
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
        <SkeletonTextBlock
          lines={item.ext === '.strm' ? 5 : 10}
          label="正在加载文件内容..."
          className="p-4 space-y-2.5 min-h-[220px]"
        />
      ) : err ? (
        <AlertBanner variant="danger" className="p-4">
          {err}
        </AlertBanner>
      ) : data?.preview_kind === 'image' ? (
        <div className="flex flex-col items-center gap-3">
          <div className="w-full rounded-lg border border-border-default bg-slate-100/70 dark:bg-surface-canvas/60 p-3 flex items-center justify-center min-h-[260px]">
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
                  ? 'border-border-success bg-surface-success/70 text-ink-success'
                  : data.strm_target_exists === false
                    ? 'border-border-warning bg-surface-warning/70 text-ink-warning'
                    : 'border-border-default bg-surface-subtle text-slate-600 dark:text-zinc-300'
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
            onChange={(e) => {
              setContent(e.target.value);
              if (saveErr) setSaveErr('');
            }}
            rows={data.ext === '.strm' ? 6 : 16}
            spellCheck={false}
            className={`${textareaCls} font-mono text-xs leading-relaxed`}
          />
          {readOnly && data.editable && (
            <div className="text-[11px] text-ink-warning">
              当前网盘账号处于只读保护状态，仅支持查看。
            </div>
          )}
        </div>
      ) : (
        <div className="rounded-lg border border-border-default bg-surface-subtle/50 p-6 text-center space-y-2">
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
