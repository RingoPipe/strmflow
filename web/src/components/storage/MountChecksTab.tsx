import { Trash2 } from 'lucide-react';
import type { CloudStatusRule } from '../../types';
import {
  Panel,
  ScrollableTable,
  Switch,
  btnDangerCls,
  btnGhostCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';

interface MountChecksTabProps {
  checks: CloudStatusRule[];
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (check: CloudStatusRule) => Promise<void>;
  onEdit: (idx: number, check: CloudStatusRule) => void;
  onDelete: (idx: number) => Promise<void>;
}

export function MountChecksTab({
  checks,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: MountChecksTabProps) {
  return (
    <Panel noPad>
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
              <tr key={m.id} className="hover:bg-surface-subtle/55 transition-colors duration-100">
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
                    <button type="button" onClick={() => onTest(m)} className={btnGhostCls}>
                      探活测试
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
    </Panel>
  );
}
