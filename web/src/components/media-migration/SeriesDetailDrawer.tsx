import { AlertCircle, ArrowRightLeft, Clapperboard, Loader2, RefreshCw } from 'lucide-react';
import { Modal } from '../ui/Modal';
import type { MediaCatalogCard } from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { MigrationSettingsPanel } from './series-detail/MigrationSettingsPanel';
import { MovieVersionsCard } from './series-detail/MovieVersionsCard';
import { SeasonProgressSection } from './series-detail/SeasonProgressSection';
import { SeriesOverviewHeader } from './series-detail/SeriesOverviewHeader';
import { useSeriesDetailDrawer } from './series-detail/useSeriesDetailDrawer';

export interface SeriesDetailDrawerProps {
  open: boolean;
  card: MediaCatalogCard | null;
  tasks: SyncTask[];
  defaultDstTaskId: string;
  posterBust?: number;
  onClose: () => void;
  onMigrated: () => void;
}

export function SeriesDetailDrawer({
  open,
  card,
  tasks,
  defaultDstTaskId,
  posterBust,
  onClose,
  onMigrated,
}: SeriesDetailDrawerProps) {
  const ctrl = useSeriesDetailDrawer({
    open,
    card,
    tasks,
    defaultDstTaskId,
    posterBust,
    onClose,
    onMigrated,
  });

  return (
    <Modal
      open={open}
      title={ctrl.detail?.card.title ?? card?.title ?? '媒体详情与无损迁移'}
      subtitle={ctrl.detail?.card.original_title || card?.cloud_path}
      headerIcon={<Clapperboard className="w-4 h-4 text-ink-success" />}
      widthCls="max-w-4xl"
      busy={ctrl.migrating}
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-ink-muted">{ctrl.footerHint}</div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={ctrl.migrating}
              className="rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
            >
              取消
            </button>
            <button
              type="button"
              onClick={() => void ctrl.handleMigrate()}
              disabled={
                ctrl.migrating ||
                !ctrl.detail ||
                !ctrl.dstTaskId ||
                Boolean(ctrl.dstSubpathError) ||
                ctrl.isCustomPostMergeIncomplete ||
                (ctrl.granularity === 'season' && !ctrl.canMigrateSeason) ||
                (ctrl.granularity === 'version' && !ctrl.selectedVersion)
              }
              aria-busy={ctrl.migrating || undefined}
              className="sf-btn-primary inline-flex items-center gap-1.5 rounded-lg border px-4 py-1.5 text-xs font-semibold shadow-sm disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
            >
              {ctrl.migrating ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <ArrowRightLeft className="w-3.5 h-3.5" aria-hidden="true" />
              )}
              {ctrl.primaryButtonLabel}
            </button>
          </div>
        </div>
      }
    >
      {ctrl.loading && !ctrl.detail ? (
        <div
          role="status"
          aria-live="polite"
          className="flex flex-col items-center justify-center py-16 text-sm text-ink-muted gap-3"
        >
          <Loader2 className="w-6 h-6 animate-spin text-ink-success" aria-hidden="true" />
          <span>正在解析多版本分集进度与官方编集信息...</span>
        </div>
      ) : ctrl.loadError && !ctrl.detail ? (
        <div
          role="alert"
          className="flex flex-col items-center justify-center py-14 px-4 text-center space-y-3 rounded-xl border border-border-danger bg-surface-danger/60"
        >
          <AlertCircle className="w-6 h-6 text-ink-danger" aria-hidden="true" />
          <div className="space-y-1">
            <div className="text-sm font-medium text-ink-primary">加载条目详情失败</div>
            <div className="text-xs text-ink-danger">{ctrl.loadError}</div>
          </div>
          <button
            type="button"
            onClick={() => void ctrl.loadDetail(true)}
            className="inline-flex items-center gap-1.5 rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
          >
            <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
            重新加载
          </button>
        </div>
      ) : ctrl.detail ? (
        <div className="space-y-5">
          <SeriesOverviewHeader
            detail={ctrl.detail}
            isMovie={ctrl.isMovie}
            currentSeasonEnded={Boolean(ctrl.currentSeason?.season_ended)}
            detailPosterSrc={ctrl.detailPosterSrc}
            posterFailed={ctrl.posterFailed}
            loading={ctrl.loading}
            savingGrouping={ctrl.savingGrouping}
            selectedGroupingValue={ctrl.selectedGroupingValue}
            onPosterError={() => ctrl.setPosterFailed(true)}
            onRefresh={() => void ctrl.loadDetail(true)}
            onGroupingChange={(value) => void ctrl.handleGroupingChange(value)}
          />

          {ctrl.isMovie && ctrl.availableVersions.length > 0 && (
            <MovieVersionsCard
              versions={ctrl.availableVersions}
              granularity={ctrl.granularity}
              selectedVersionKey={ctrl.selectedVersionKey}
              onSelectVersionForMigrate={ctrl.handleSelectVersionForMigrate}
            />
          )}

          {!ctrl.isMovie && ctrl.safeSeasons.length > 0 && (
            <SeasonProgressSection
              seasons={ctrl.safeSeasons}
              activeSeason={ctrl.activeSeason}
              currentSeason={ctrl.currentSeason}
              groupingMode={ctrl.detail.card.grouping_mode}
              granularity={ctrl.granularity}
              selectedVersionKey={ctrl.selectedVersionKey}
              onSelectSeason={ctrl.setActiveSeason}
              onSelectVersionForMigrate={ctrl.handleSelectVersionForMigrate}
              onMergeCluster={ctrl.handleMergeClusterInPlace}
            />
          )}

          <MigrationSettingsPanel
            isMovie={ctrl.isMovie}
            currentSeason={ctrl.currentSeason}
            granularity={ctrl.granularity}
            onGranularityChange={ctrl.setGranularity}
            canMigrateSeason={ctrl.canMigrateSeason}
            canMigrateVersion={ctrl.canMigrateVersion}
            availableVersions={ctrl.availableVersions}
            selectedVersionKey={ctrl.selectedVersionKey}
            onSelectedVersionKeyChange={ctrl.setSelectedVersionKey}
            activeCluster={ctrl.activeCluster}
            includeClusterMembers={ctrl.includeClusterMembers}
            onIncludeClusterMembersChange={ctrl.setIncludeClusterMembers}
            postMergeChoice={ctrl.postMergeChoice}
            onPostMergeChoiceChange={ctrl.setPostMergeChoice}
            postMergeCustomGroup={ctrl.postMergeCustomGroup}
            onPostMergeCustomGroupChange={ctrl.setPostMergeCustomGroup}
            customPostMergeError={ctrl.customPostMergeError}
            targetTasks={ctrl.targetTasks}
            dstTaskId={ctrl.dstTaskId}
            onDstTaskIdChange={ctrl.setDstTaskId}
            dstSubpath={ctrl.dstSubpath}
            onDstSubpathChange={ctrl.setDstSubpath}
            dstSubpathError={ctrl.dstSubpathError}
            conflictPolicy={ctrl.conflictPolicy}
            onConflictPolicyChange={ctrl.setConflictPolicy}
            sharedMetaMode={ctrl.sharedMetaMode}
            onSharedMetaModeChange={ctrl.setSharedMetaMode}
            refreshEmby={ctrl.refreshEmby}
            onRefreshEmbyChange={ctrl.setRefreshEmby}
            refreshRclone={ctrl.refreshRclone}
            onRefreshRcloneChange={ctrl.setRefreshRclone}
          />
        </div>
      ) : null}
    </Modal>
  );
}
