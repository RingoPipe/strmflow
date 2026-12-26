import { useCallback, useEffect, useRef, useState } from 'react';
import type { CloudNode } from '../../types/drives';
import { isAbortError } from '../../api/client';
import { drivesApi } from '../../api/drives';

export interface CloudTreeBreadcrumb {
  id: string;
  name: string;
}

export interface CloudTreeLoadResult<TNode = CloudNode> {
  currentPath: string;
  items: TNode[];
}

export type CloudTreeNodeLoader<TNode = CloudNode> = (params: {
  rootId: string;
  folderId: string;
  signal?: AbortSignal;
}) => Promise<CloudTreeLoadResult<TNode>>;

export const defaultCloudTreeLoader: CloudTreeNodeLoader<CloudNode> = async ({
  rootId,
  folderId,
  signal,
}) => {
  const targetParentId = folderId || rootId;
  const res = await drivesApi.browseTree(rootId, targetParentId, { signal });
  return {
    currentPath: res.current_path,
    items: res.items,
  };
};

interface UseCloudTreeBrowserOptions<TNode = CloudNode> {
  initialRootId?: string;
  loader?: CloudTreeNodeLoader<TNode>;
  onError?: (err: Error) => void;
}

export function useCloudTreeBrowser<TNode = CloudNode>({
  initialRootId = '',
  loader = defaultCloudTreeLoader as unknown as CloudTreeNodeLoader<TNode>,
  onError,
}: UseCloudTreeBrowserOptions<TNode> = {}) {
  const [rootId, setRootId] = useState(initialRootId);
  const [currentPath, setCurrentPath] = useState('/');
  const [breadcrumbs, setBreadcrumbs] = useState<CloudTreeBreadcrumb[]>([]);
  const [items, setItems] = useState<TNode[]>([]);
  const [loading, setLoading] = useState(false);

  const loaderRef = useRef(loader);
  loaderRef.current = loader;
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;
  const requestSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestSeqRef.current += 1;
      abortRef.current?.abort();
    };
  }, []);

  const browse = useCallback(
    async (
      nextRootId: string,
      rootLabel: string,
      folderId = '',
      folderLabel = ''
    ): Promise<boolean> => {
      if (!nextRootId || !mountedRef.current) return false;
      abortRef.current?.abort();
      const ctrl = new AbortController();
      abortRef.current = ctrl;
      const reqId = ++requestSeqRef.current;
      setLoading(true);
      setRootId(nextRootId);
      try {
        const res = await loaderRef.current({
          rootId: nextRootId,
          folderId: folderId || nextRootId,
          signal: ctrl.signal,
        });
        if (!mountedRef.current || reqId !== requestSeqRef.current) return false;

        setCurrentPath(res.currentPath);
        setItems(res.items);

        if (!folderId || folderId === nextRootId) {
          setBreadcrumbs([{ id: nextRootId, name: rootLabel || nextRootId }]);
        } else if (folderLabel) {
          setBreadcrumbs((prev) => {
            const idx = prev.findIndex((b) => b.id === folderId);
            if (idx >= 0) return prev.slice(0, idx + 1);
            return [...prev, { id: folderId, name: folderLabel }];
          });
        }
        return true;
      } catch (e: unknown) {
        if (isAbortError(e)) return false;
        if (mountedRef.current && reqId === requestSeqRef.current) {
          const err = e instanceof Error ? e : new Error(String(e));
          onErrorRef.current?.(err);
        }
        return false;
      } finally {
        if (mountedRef.current && reqId === requestSeqRef.current) {
          setLoading(false);
        }
      }
    },
    []
  );

  const reset = useCallback(() => {
    abortRef.current?.abort();
    abortRef.current = null;
    requestSeqRef.current += 1;
    setCurrentPath('/');
    setBreadcrumbs([]);
    setItems([]);
    setLoading(false);
  }, []);

  return {
    rootId,
    setRootId,
    currentPath,
    breadcrumbs,
    items,
    loading,
    browse,
    reset,
  };
}
