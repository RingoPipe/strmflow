import { Trash2 } from 'lucide-react';
import type { RcloneTarget } from '../../types';
import {
  Panel,
  ScrollableTable,
  Switch,
  btnDangerCls,
  btnGhostCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import { countRcloneRules } from './storageHelpers';

interface RcloneTargetsTabProps {
  targets: RcloneTarget[];
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (target: RcloneTarget) => Promise<void>;
  onEdit: (idx: number, target: RcloneTarget) => void;
  onDelete: (idx: number, target: RcloneTarget) => Promise<void>;
}

export function RcloneTargetsTab({
  targets,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: RcloneTargetsTabProps) {
  return (
    <Panel noPad>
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
              <tr key={rc.id} className="hover:bg-surface-subtle/55 transition-colors duration-100">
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
                <td className={`${tableTdCls} border-b-0 text-xs`}>{rc.wait_sync ? '是' : '否'}</td>
                <td className={`${tableTdCls} border-b-0 font-mono text-xs`}>
                  {countRcloneRules(rc)}
                </td>
                <td className={`${tableTdCls} border-b-0 text-right whitespace-nowrap`}>
                  <div className="inline-flex items-center justify-end gap-1.5">
                    <button type="button" onClick={() => onTest(rc)} className={btnGhostCls}>
                      测试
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
    </Panel>
  );
}
