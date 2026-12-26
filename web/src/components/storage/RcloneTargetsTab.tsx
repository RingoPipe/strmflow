import { Trash2 } from 'lucide-react';
import type { RcloneTarget } from '../../types/config';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Switch } from '../ui/FormControls';
import { btnDangerCls, btnGhostCls, tableTdCls, tableThCls } from '../ui/styles';
import { countRcloneRules } from './storageHelpers';

interface RcloneTargetsTabProps {
  targets: RcloneTarget[];
  testingId?: string | null;
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (target: RcloneTarget) => Promise<void>;
  onEdit: (idx: number, target: RcloneTarget) => void;
  onDelete: (idx: number, target: RcloneTarget) => Promise<void>;
}

export function RcloneTargetsTab({
  targets,
  testingId = null,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: RcloneTargetsTabProps) {
  const isMobile = useIsMobile();

  return (
    <Panel noPad title="Rclone RC 实例" count={targets.length}>
      {isMobile ? (
        targets.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">暂无 Rclone RC 实例</div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {targets.map((rc, idx) => (
              <div key={rc.id} className="p-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-medium text-sm text-ink-primary break-words">
                      {rc.name}
                    </div>
                    <div className="mt-0.5 font-mono text-xs text-ink-secondary break-all">
                      {rc.host}
                    </div>
                    <div className="mt-0.5 font-mono text-[11px] text-ink-muted break-all">
                      {rc.endpoint} · 等待同步 {rc.wait_sync ? '是' : '否'} · {countRcloneRules(rc)}{' '}
                      条规则
                    </div>
                  </div>
                  <Switch
                    checked={rc.enabled}
                    ariaLabel={`启用 Rclone ${rc.name}`}
                    onChange={(v) => onToggle(idx, v)}
                  />
                </div>
                <div className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    disabled={testingId === rc.id}
                    aria-busy={testingId === rc.id || undefined}
                    onClick={() => onTest(rc)}
                    className={btnGhostCls}
                  >
                    {testingId === rc.id ? '测试中...' : '测试'}
                  </button>
                  <button type="button" onClick={() => onEdit(idx, rc)} className={btnGhostCls}>
                    编辑
                  </button>
                  <button
                    type="button"
                    aria-label={`删除 Rclone ${rc.name}`}
                    onClick={() => onDelete(idx, rc)}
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
        <ScrollableTable label="Rclone RC 实例列表">
          <thead>
            <tr>
              <th scope="col" className={tableThCls}>
                启用
              </th>
              <th scope="col" className={tableThCls}>
                名称
              </th>
              <th scope="col" className={tableThCls}>
                RC 地址
              </th>
              <th scope="col" className={tableThCls}>
                接口路径
              </th>
              <th scope="col" className={tableThCls}>
                等待同步
              </th>
              <th scope="col" className={tableThCls}>
                映射规则数
              </th>
              <th scope="col" className={`${tableThCls} text-right`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {targets.length === 0 ? (
              <tr>
                <td colSpan={7} className="py-10 text-center text-xs text-ink-muted">
                  暂无 Rclone RC 实例
                </td>
              </tr>
            ) : (
              targets.map((rc, idx) => (
                <tr
                  key={rc.id}
                  className="hover:bg-surface-subtle/55 transition-colors duration-100"
                >
                  <td className={`${tableTdCls} border-b-0`}>
                    <Switch
                      checked={rc.enabled}
                      ariaLabel={`启用 Rclone ${rc.name}`}
                      onChange={(v) => onToggle(idx, v)}
                    />
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-medium text-ink-primary`}>
                    {rc.name}
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>{rc.host}</td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs text-ink-muted`}>
                    {rc.endpoint}
                  </td>
                  <td className={`${tableTdCls} border-b-0 text-xs`}>
                    {rc.wait_sync ? '是' : '否'}
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>
                    {countRcloneRules(rc)}
                  </td>
                  <td className={`${tableTdCls} border-b-0 text-right whitespace-nowrap`}>
                    <div className="inline-flex items-center justify-end gap-1.5">
                      <button
                        type="button"
                        disabled={testingId === rc.id}
                        aria-busy={testingId === rc.id || undefined}
                        onClick={() => onTest(rc)}
                        className={btnGhostCls}
                      >
                        {testingId === rc.id ? '测试中...' : '测试'}
                      </button>
                      <button type="button" onClick={() => onEdit(idx, rc)} className={btnGhostCls}>
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除 Rclone ${rc.name}`}
                        onClick={() => onDelete(idx, rc)}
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
