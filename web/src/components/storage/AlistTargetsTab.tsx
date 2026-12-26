import { Trash2 } from 'lucide-react';
import type { AlistTarget } from '../../types/config';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Switch } from '../ui/FormControls';
import { btnDangerCls, btnGhostCls, tableTdCls, tableThCls } from '../ui/styles';

interface AlistTargetsTabProps {
  targets: AlistTarget[];
  testingId?: string | null;
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (target: AlistTarget) => Promise<void>;
  onEdit: (idx: number, target: AlistTarget) => void;
  onDelete: (idx: number, target: AlistTarget) => Promise<void>;
}

export function AlistTargetsTab({
  targets,
  testingId = null,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: AlistTargetsTabProps) {
  const isMobile = useIsMobile();

  return (
    <Panel noPad title="Alist 缓存实例" count={targets.length}>
      {isMobile ? (
        targets.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">暂无 Alist 实例</div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {targets.map((al, idx) => (
              <div key={al.id} className="p-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-medium text-sm text-ink-primary break-words">
                      {al.name}
                    </div>
                    <div className="mt-0.5 font-mono text-xs text-ink-secondary break-all">
                      {al.host}
                    </div>
                    <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
                      路径规则数：{al.mappings.length}
                    </div>
                  </div>
                  <Switch
                    checked={al.enabled}
                    ariaLabel={`启用 Alist ${al.name}`}
                    onChange={(v) => onToggle(idx, v)}
                  />
                </div>
                <div className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    disabled={testingId === al.id}
                    aria-busy={testingId === al.id || undefined}
                    onClick={() => onTest(al)}
                    className={btnGhostCls}
                  >
                    {testingId === al.id ? '测试中...' : '测试'}
                  </button>
                  <button type="button" onClick={() => onEdit(idx, al)} className={btnGhostCls}>
                    编辑
                  </button>
                  <button
                    type="button"
                    aria-label={`删除 Alist ${al.name}`}
                    onClick={() => onDelete(idx, al)}
                    className={btnDangerCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )
      ) : (
        <ScrollableTable label="Alist 缓存刷新实例列表">
          <thead>
            <tr>
              <th scope="col" className={tableThCls}>
                启用
              </th>
              <th scope="col" className={tableThCls}>
                名称
              </th>
              <th scope="col" className={tableThCls}>
                服务地址
              </th>
              <th scope="col" className={tableThCls}>
                路径规则数
              </th>
              <th scope="col" className={`${tableThCls} text-right`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {targets.length === 0 ? (
              <tr>
                <td colSpan={5} className="py-10 text-center text-xs text-ink-muted">
                  暂无 Alist 实例
                </td>
              </tr>
            ) : (
              targets.map((al, idx) => (
                <tr
                  key={al.id}
                  className="hover:bg-surface-subtle/55 transition-colors duration-100"
                >
                  <td className={`${tableTdCls} border-b-0`}>
                    <Switch
                      checked={al.enabled}
                      ariaLabel={`启用 Alist ${al.name}`}
                      onChange={(v) => onToggle(idx, v)}
                    />
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-medium text-ink-primary`}>
                    {al.name}
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>{al.host}</td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>
                    {al.mappings.length}
                  </td>
                  <td className={`${tableTdCls} border-b-0 text-right whitespace-nowrap`}>
                    <div className="inline-flex items-center justify-end gap-1.5">
                      <button
                        type="button"
                        disabled={testingId === al.id}
                        aria-busy={testingId === al.id || undefined}
                        onClick={() => onTest(al)}
                        className={btnGhostCls}
                      >
                        {testingId === al.id ? '测试中...' : '测试'}
                      </button>
                      <button type="button" onClick={() => onEdit(idx, al)} className={btnGhostCls}>
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除 Alist ${al.name}`}
                        onClick={() => onDelete(idx, al)}
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      </button>
                    </div>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </ScrollableTable>
      )}
    </Panel>
  );
}
