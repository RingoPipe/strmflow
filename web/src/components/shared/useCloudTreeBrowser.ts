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
  const [rootId, setRootIdState] = useState(initialRootId);
  const [currentPath, setCurrentPath] = useState('/');
  const [breadcrumbs, setBreadcrumbs] = useState<CloudTreeBreadcrumb[]>([]);
  const [items, setItems] = useState<TNode[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loaderRef = useRef(loader);
  loaderRef.current = loader;
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;
  const activeRootIdRef = useRef(initialRootId);
  const lastRequestRef = useRef<{
    rootId: string;
    rootLabel: string;
    folderId: string;
    folderLabel: string;
  } | null>(null);
  const requestSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);

  const setRootId = useCallback((next: string | ((prev: string) => string)) => {
    setRootIdState((prev) => {
      const resolved = typeof next === 'function' ? next(prev) : next;
      activeRootIdRef.current = resolved;
      return resolved;
    });
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestSeqRef.current += 1;
      abortRef.current?.abort();
      abortRef.current = null;
    };
  }, []);

  const browse = useCallback(
    async (
      nextRootId: string,
      rootLabel: string,
      folderId = '',
      folderLabel = ''
    ): Promise<boolean> => {
      if (!nextRootId || !nextRootId.trim() || !mountedRef.current) return false;
      abortRef.current?.abort();
      const ctrl = new AbortController();
      abortRef.current = ctrl;
      const reqId = ++requestSeqRef.current;
      const switchedRoot = Boolean(
        activeRootIdRef.current && activeRootIdRef.current !== nextRootId
      );
      activeRootIdRef.current = nextRootId;
      lastRequestRef.current = {
        rootId: nextRootId,
        rootLabel,
        folderId,
        folderLabel,
      };

      setLoading(true);
      setError(null);
      setRootIdState(nextRootId);
      if (switchedRoot) {
        setCurrentPath('/');
        setBreadcrumbs([]);
        setItems([]);
      }

      try {
        const res = await loaderRef.current({
          rootId: nextRootId,
          folderId: folderId || nextRootId,
          signal: ctrl.signal,
        });
        if (!mountedRef.current || ctrl.signal.aborted || reqId !== requestSeqRef.current) {
          return false;
        }

        setCurrentPath(res.currentPath);
        setItems(res.items);
        setError(null);

        if (!folderId || folderId === nextRootId) {
          setBreadcrumbs([{ id: nextRootId, name: rootLabel || nextRootId }]);
        } else if (folderLabel) {
          setBreadcrumbs((prev) => {
            const idx = prev.findIndex((b) => b.id === folderId);
            if (idx >= 0) return prev.slice(0, idx + 1);
            const base =
              prev.length === 0 || prev[0].id !== nextRootId
                ? [{ id: nextRootId, name: rootLabel || nextRootId }]
                : prev;
            return [...base, { id: folderId, name: folderLabel }];
          });
        }
        return true;
      } catch (e: unknown) {
        if (isAbortError(e) || ctrl.signal.aborted) return false;
        if (mountedRef.current && reqId === requestSeqRef.current) {
          const err = e instanceof Error ? e : new Error(String(e));
          setError(err.message || '加载目录失败');
          onErrorRef.current?.(err);
        }
        return false;
      } finally {
        if (abortRef.current === ctrl) {
          abortRef.current = null;
        }
        if (mountedRef.current && reqId === requestSeqRef.current) {
          setLoading(false);
        }
      }
    },
    []
  );

  const retry = useCallback(async (): Promise<boolean> => {
    const last = lastRequestRef.current;
    if (!last || !mountedRef.current) return false;
    return browse(last.rootId, last.rootLabel, last.folderId, last.folderLabel);
  }, [browse]);

  const reset = useCallback(() => {
    abortRef.current?.abort();
    abortRef.current = null;
    requestSeqRef.current += 1;
    lastRequestRef.current = null;
    setCurrentPath('/');
    setBreadcrumbs([]);
    setItems([]);
    setError(null);
    setLoading(false);
  }, []);

  return {
    rootId,
    setRootId,
    currentPath,
    breadcrumbs,
    items,
    loading,
    error,
    browse,
    retry,
    reset,
  };
}
