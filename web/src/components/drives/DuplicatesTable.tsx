import { memo, useEffect, useMemo, useState } from 'react';
import type { DuplicateSiblingGroup } from '../../types/drives';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { SkeletonTableRows } from '../ui/Status';
import { tableThCls } from '../ui/styles';
import { DuplicateGroupRow } from './duplicates-table/DuplicateGroupRow';
import { DuplicatesPagination } from './duplicates-table/DuplicatesPagination';

export const DuplicatesTable = memo(function DuplicatesTable({
  groups,
  totalLoaded,
  loading,
}: {
  groups: DuplicateSiblingGroup[];
  totalLoaded: number;
  loading: boolean;
}) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);

  useEffect(() => {
    setPage(1);
  }, [groups, pageSize]);

  const totalPages = Math.max(1, Math.ceil(groups.length / pageSize));
  const safePage = Math.min(page, totalPages);
  const startIdx = (safePage - 1) * pageSize;
  const pageItems = useMemo(
    () => groups.slice(startIdx, startIdx + pageSize),
    [groups, startIdx, pageSize]
  );

  return (
    <Panel noPad title="同目录重名项" count={groups.length}>
      <ScrollableTable
        label="同目录重名项列表"
        className="h-[calc(100vh-335px)] min-h-[340px] overflow-y-auto"
      >
        <thead>
          <tr>
            <th scope="col" className={tableThCls}>
              父目录路径
            </th>
            <th scope="col" className={tableThCls}>
              重名文件/目录名
            </th>
            <th scope="col" className={`${tableThCls} whitespace-nowrap`}>
              诊断状态
            </th>
            <th scope="col" className={`${tableThCls} w-16`}>
              份数
            </th>
            <th scope="col" className={tableThCls}>
              各副本详情（大小 / 子项 / 直达链接）
            </th>
          </tr>
        </thead>
        <tbody className="sf-tbody">
          {loading ? (
            <SkeletonTableRows cols={5} rows={5} label="检测中..." />
          ) : pageItems.length === 0 ? (
            <tr>
              <td colSpan={5} className="py-12 text-center text-xs text-ink-muted">
                {totalLoaded === 0
                  ? '未发现同目录重名项（如仍有 0B 空文件或空目录，也可点右上角一键整合清理）'
                  : '当前筛选条件下无匹配项'}
              </td>
            </tr>
          ) : (
            pageItems.map((group, i) => (
              <DuplicateGroupRow
                key={`${group.parent_id}-${group.name}-${startIdx + i}`}
                group={group}
              />
            ))
          )}
        </tbody>
      </ScrollableTable>
      {groups.length > 0 && (
        <DuplicatesPagination
          totalCount={groups.length}
          startIdx={startIdx}
          pageSize={pageSize}
          safePage={safePage}
          totalPages={totalPages}
          onPageSizeChange={setPageSize}
          onPrevPage={() => setPage((p) => Math.max(1, p - 1))}
          onNextPage={() => setPage((p) => Math.min(totalPages, p + 1))}
        />
      )}
    </Panel>
  );
});
