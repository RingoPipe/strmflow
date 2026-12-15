import { Trash2 } from 'lucide-react';
import type { AlistTarget } from '../../types';
import {
  Panel,
  ScrollableTable,
  Switch,
  btnDangerCls,
  btnGhostCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';

interface AlistTargetsTabProps {
  targets: AlistTarget[];
  onToggle: (idx: number, enabled: boolean) => Promise<void>;
  onTest: (target: AlistTarget) => Promise<void>;
  onEdit: (idx: number, target: AlistTarget) => void;
  onDelete: (idx: number, target: AlistTarget) => Promise<void>;
}

export function AlistTargetsTab({
  targets,
  onToggle,
  onTest,
  onEdit,
  onDelete,
}: AlistTargetsTabProps) {
  return (
    <Panel noPad>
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
              <tr key={al.id} className="hover:bg-surface-subtle/55 transition-colors duration-100">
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
                    <button type="button" onClick={() => onTest(al)} className={btnGhostCls}>
                      测试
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
    </Panel>
  );
}
