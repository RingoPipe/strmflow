import { useEffect, useRef, useState } from 'react';
import type { MergeableVersionCluster, SeasonCatalogDetail } from '../../types/mediaCatalog';
import { EpisodeMatrixGrid } from './episode-matrix/EpisodeMatrixGrid';
import { MergeableClusterBanner } from './episode-matrix/MergeableClusterBanner';
import { computeMatrixLayout, validateReleaseGroupName } from './episode-matrix/episodeMatrixUtils';

export interface EpisodeProgressMatrixProps {
  season: SeasonCatalogDetail;
  groupingMode?: string;
  selectedVersionKey?: string;
  onSelectVersionForMigrate?: (versionKey: string) => void;
  onMergeCluster?: (cluster: MergeableVersionCluster, targetGroup: string) => Promise<void>;
}

export function EpisodeProgressMatrix({
  season,
  groupingMode,
  selectedVersionKey,
  onSelectVersionForMigrate,
  onMergeCluster,
}: EpisodeProgressMatrixProps) {
  const [dismissedClusters, setDismissedClusters] = useState<string[]>([]);
  const [clusterTargetChoice, setClusterTargetChoice] = useState<Record<string, string>>({});
  const [clusterCustomTarget, setClusterCustomTarget] = useState<Record<string, string>>({});
  const [clusterErrors, setClusterErrors] = useState<Record<string, string>>({});
  const [mergingClusterId, setMergingClusterId] = useState<string | null>(null);
  const mergingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const safeVersions = Array.isArray(season?.versions) ? season.versions : [];
  const safeClusters = Array.isArray(season?.mergeable_clusters) ? season.mergeable_clusters : [];
  const visibleClusters = safeClusters.filter((c) => !dismissedClusters.includes(c.cluster_id));
  const showQuickMigrate = Boolean(onSelectVersionForMigrate);
  const layout = computeMatrixLayout(season, showQuickMigrate);

  if (safeVersions.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border-default bg-surface-subtle/50 px-4 py-8 text-center text-sm text-ink-muted">
        当前季尚未解析到可识别集号的视频文件
      </div>
    );
  }

  const handleMergeClick = async (cluster: MergeableVersionCluster) => {
    if (!onMergeCluster || mergingRef.current) return;
    const choice = clusterTargetChoice[cluster.cluster_id] ?? cluster.suggested_release_group;
    const resolved =
      choice === '__custom__' ? (clusterCustomTarget[cluster.cluster_id] ?? '').trim() : choice;
    if (choice === '__custom__' && validateReleaseGroupName(resolved) !== null) return;
    if (!resolved) return;

    mergingRef.current = true;
    setMergingClusterId(cluster.cluster_id);
    setClusterErrors((prev) => {
      if (!prev[cluster.cluster_id]) return prev;
      const next = { ...prev };
      delete next[cluster.cluster_id];
      return next;
    });
    try {
      await onMergeCluster(cluster, resolved);
    } catch (err) {
      if (mountedRef.current) {
        setClusterErrors((prev) => ({
          ...prev,
          [cluster.cluster_id]: err instanceof Error ? err.message : '版本命名合并失败',
        }));
      }
    } finally {
      mergingRef.current = false;
      if (mountedRef.current) {
        setMergingClusterId(null);
      }
    }
  };

  return (
    <div className="space-y-2.5">
      <EpisodeMatrixGrid
        season={season}
        groupingMode={groupingMode}
        layout={layout}
        selectedVersionKey={selectedVersionKey}
        showQuickMigrate={showQuickMigrate}
        onSelectVersionForMigrate={onSelectVersionForMigrate}
      />

      {visibleClusters.map((cluster) => {
        const choice = clusterTargetChoice[cluster.cluster_id] ?? cluster.suggested_release_group;
        const customVal = clusterCustomTarget[cluster.cluster_id] ?? '';
        return (
          <MergeableClusterBanner
            key={cluster.cluster_id}
            cluster={cluster}
            choice={choice}
            customValue={customVal}
            isMerging={mergingClusterId === cluster.cluster_id}
            canMerge={Boolean(onMergeCluster)}
            errorMessage={clusterErrors[cluster.cluster_id] ?? null}
            onDismiss={() => setDismissedClusters((prev) => [...prev, cluster.cluster_id])}
            onChoiceChange={(value) =>
              setClusterTargetChoice((prev) => ({
                ...prev,
                [cluster.cluster_id]: value,
              }))
            }
            onCustomValueChange={(value) =>
              setClusterCustomTarget((prev) => ({
                ...prev,
                [cluster.cluster_id]: value,
              }))
            }
            onMerge={() => void handleMergeClick(cluster)}
          />
        );
      })}
    </div>
  );
}
