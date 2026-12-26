import { useEffect, useRef, useState } from 'react';
import type { FmEntry, FmPreviewResp } from '../../../../types/filemanager';
import { isAbortError } from '../../../../api/client';
import { fileManagerApi } from '../../../../api/filemanager';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import { canSavePreviewContent } from './previewEditHelpers';

export interface UsePreviewEditModalParams {
  medium: string;
  driveId: string;
  item: FmEntry;
  readOnly: boolean;
  onClose: () => void;
  onSaved: () => void;
}

export function usePreviewEditModal({
  medium,
  driveId,
  item,
  readOnly,
  onClose,
  onSaved,
}: UsePreviewEditModalParams) {
  const [data, setData] = useState<FmPreviewResp | null>(null);
  const [content, setContent] = useState('');
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const mountedRef = useRef(true);
  const [err, setErr] = useState('');
  const [saveErr, setSaveErr] = useState('');

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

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

  const canEdit = Boolean(data?.editable && !readOnly);
  const canSave = canSavePreviewContent(data, readOnly, content);

  const handleContentChange = (nextContent: string) => {
    setContent(nextContent);
    if (saveErr) setSaveErr('');
  };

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
      if (mountedRef.current) {
        onClose();
      }
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '保存失败');
      if (mountedRef.current) {
        setSaveErr(msg);
      }
      notify('error', msg);
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  return {
    data,
    content,
    loading,
    saving,
    err,
    saveErr,
    canEdit,
    canSave,
    handleContentChange,
    handleSave,
  };
}
