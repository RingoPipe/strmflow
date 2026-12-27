import { useId } from 'react';
import { FilePlus2, Loader2, Trash2 } from 'lucide-react';
import type { FmCompareStrmResp } from '../../../../types/filemanager';
import { formatBytes } from '../../../../utils/format';
import { PathDisplay } from '../../../ui/PathDisplay';
import { TabPanel, UnderlineTabs } from '../../../ui/UnderlineTabs';
import { btnDangerToolbarCls, btnPrimaryCls } from '../../../ui/styles';
import type { CompareStrmTab } from './useCompareStrmModal';

export function CompareStrmResultsPanel({
  result,
  tab,
  fixing,
  onTabChange,
  onGenerateMissing,
  onDeleteOrphans,
}: {
  result: FmCompareStrmResp;
  tab: CompareStrmTab;
  fixing: boolean;
  onTabChange: (tab: CompareStrmTab) => void;
  onGenerateMissing: () => void;
  onDeleteOrphans: () => void;
}) {
  const tabsPrefix = useId();

  return (
    <>
      <UnderlineTabs
        ariaLabel="STRM 差异对比结果视图"
        idPrefix={tabsPrefix}
        active={tab}
        onChange={onTabChange}
        tabs={[
          { key: 'missing', label: '本地缺失', count: result.missing_local.length },
          { key: 'orphan', label: '本地孤儿', count: result.orphan_local.length },
        ]}
        right={
          tab === 'missing' && result.missing_local.length > 0 ? (
            <button
              type="button"
              disabled={fixing}
              onClick={onGenerateMissing}
              className={btnPrimaryCls}
            >
              {fixing ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <FilePlus2 className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              补生成缺失 STRM
            </button>
          ) : tab === 'orphan' && result.orphan_local.length > 0 ? (
            <button
              type="button"
              disabled={fixing}
              onClick={onDeleteOrphans}
              className={btnDangerToolbarCls}
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              清理全部孤儿
            </button>
          ) : null
        }
      />

      <TabPanel
        id={`${tabsPrefix}-panel-${tab}`}
        labelledBy={`${tabsPrefix}-tab-${tab}`}
        className="rounded-lg border border-border-default max-h-64 overflow-y-auto divide-y divide-border-subtle"
      >
        {tab === 'missing' ? (
          result.missing_local.length === 0 ? (
            <div className="py-10 text-center text-xs text-ink-muted">
              本地 STRM 完整，没有缺失项
            </div>
          ) : (
            result.missing_local.map((m) => (
              <div
                key={m.node_id}
                className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
              >
                <div className="min-w-0 flex-1">
                  <PathDisplay value={m.rel_path} className="text-ink-primary" />
                </div>
                <span className="font-mono text-ink-muted shrink-0">{formatBytes(m.size)}</span>
              </div>
            ))
          )
        ) : result.orphan_local.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">没有发现孤儿 STRM 文件</div>
        ) : (
          result.orphan_local.map((o) => (
            <div
              key={o.local_path}
              className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
            >
              <div className="min-w-0 flex-1">
                <PathDisplay value={o.rel_path} className="text-ink-primary" />
              </div>
              <span className="text-[11px] text-ink-danger shrink-0">仅本地存在</span>
            </div>
          ))
        )}
      </TabPanel>
    </>
  );
}
