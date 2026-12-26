import { Trash2 } from 'lucide-react';
import type { CloudStatusRule } from '../../types/config';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Switch } from '../ui/FormControls';
import { btnDangerCls, btnGhostCls, tableTdCls, tableThCls } from '../ui/styles';

interface MountChecksTabProps {
  checks: CloudStatusRule[];
  testingId?: string | null;
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (check: CloudStatusRule) => Promise<void>;
  onEdit: (idx: number, check: CloudStatusRule) => void;
  onDelete: (idx: number) => Promise<void>;
}

export function MountChecksTab({
  checks,
  testingId = null,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: MountChecksTabProps) {
  const isMobile = useIsMobile();

  return (
    <Panel noPad title="掉盘检测规则" count={checks.length}>
      {isMobile ? (
        checks.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">暂无掉盘检测配置组</div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {checks.map((m, idx) => (
              <div key={m.id} className="p-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-medium text-sm text-ink-primary break-words">{m.name}</div>
                    {m.sign_file && (
                      <div className="mt-0.5 font-mono text-xs text-ink-secondary break-all">
                        本地：{m.sign_file}
                      </div>
                    )}
                    {m.sign_file_url && (
                      <div className="mt-0.5 font-mono text-[11px] text-ink-muted break-all">
                        远程：{m.sign_file_url}
                      </div>
                    )}
                  </div>
                  <Switch
                    checked={m.enabled}
                    ariaLabel={`启用掉盘检测 ${m.name}`}
                    onChange={(v) => onToggle(idx, v)}
                  />
                </div>
                <div className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    disabled={testingId === m.id}
                    aria-busy={testingId === m.id || undefined}
                    onClick={() => onTest(m)}
                    className={btnGhostCls}
                  >
                    {testingId === m.id ? '探活中...' : '探活测试'}
                  </button>
                  <button type="button" onClick={() => onEdit(idx, m)} className={btnGhostCls}>
                    编辑
                  </button>
                  <button
                    type="button"
                    aria-label={`删除掉盘检测 ${m.name}`}
                    onClick={() => onDelete(idx)}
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
        <ScrollableTable label="掉盘检测配置列表">
          <thead>
            <tr>
              <th scope="col" className={tableThCls}>
                启用
              </th>
              <th scope="col" className={tableThCls}>
                配置组名称
              </th>
              <th scope="col" className={tableThCls}>
                本地标志文件 (sign_file)
              </th>
              <th scope="col" className={tableThCls}>
                远程探活 URL
              </th>
              <th scope="col" className={`${tableThCls} text-right`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {checks.length === 0 ? (
              <tr>
                <td colSpan={5} className="py-10 text-center text-xs text-ink-muted">
                  暂无掉盘检测配置组
                </td>
              </tr>
            ) : (
              checks.map((m, idx) => (
                <tr
                  key={m.id}
                  className="hover:bg-surface-subtle/55 transition-colors duration-100"
                >
                  <td className={`${tableTdCls} border-b-0`}>
                    <Switch
                      checked={m.enabled}
                      ariaLabel={`启用掉盘检测 ${m.name}`}
                      onChange={(v) => onToggle(idx, v)}
                    />
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-medium text-ink-primary`}>
                    {m.name}
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>
                    {m.sign_file || '-'}
                  </td>
                  <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>
                    {m.sign_file_url || '-'}
                  </td>
                  <td className={`${tableTdCls} border-b-0 text-right whitespace-nowrap`}>
                    <div className="inline-flex items-center justify-end gap-1.5">
                      <button
                        type="button"
                        disabled={testingId === m.id}
                        aria-busy={testingId === m.id || undefined}
                        onClick={() => onTest(m)}
                        className={btnGhostCls}
                      >
                        {testingId === m.id ? '探活中...' : '探活测试'}
                      </button>
                      <button type="button" onClick={() => onEdit(idx, m)} className={btnGhostCls}>
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除掉盘检测 ${m.name}`}
                        onClick={() => onDelete(idx)}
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
