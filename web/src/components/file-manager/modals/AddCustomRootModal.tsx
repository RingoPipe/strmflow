import React, { useState } from 'react';
import { FolderPlus, Loader2 } from 'lucide-react';
import { fileManagerApi } from '../../../api/filemanager';
import { Modal, btnPrimaryCls, btnSecondaryCls, inputCls } from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

export function AddCustomRootModal({
  open = true,
  onClose,
  onAdded,
  notify,
}: {
  open?: boolean;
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
      await fileManagerApi.fmAddRoot(name.trim(), path.trim());
      notify('success', `已添加本地目录「${name.trim() || path.trim()}」`);
      onAdded();
      onClose();
    } catch (err: unknown) {
      notify('error', getErrorMessage(err, '添加失败'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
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
            {saving ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <FolderPlus className="h-3.5 w-3.5" />
            )}
            添加
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void handleAdd(e)} className="space-y-3.5">
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
            显示名称（选填）
          </label>
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="例如：下载目录 / 媒体库"
            className={inputCls}
          />
        </div>
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
            容器内绝对路径
          </label>
          <input
            value={path}
            onChange={(e) => setPath(e.target.value)}
            placeholder="/Media 或 /data"
            className={`${inputCls} font-mono`}
          />
          <p className="mt-1.5 text-[11px] text-ink-muted">
            系统目录（如 `/`、`/etc`、`/usr`）仅可浏览，禁止删除或移动。
          </p>
        </div>
      </form>
    </Modal>
  );
}
