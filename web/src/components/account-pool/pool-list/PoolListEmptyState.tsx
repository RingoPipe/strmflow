import { Layers, Plus } from 'lucide-react';
import { Panel } from '../../ui/Layout';
import { btnPrimaryCls } from '../../ui/styles';

interface PoolListEmptyStateProps {
  onCreatePool: () => void;
}

export function PoolListEmptyState({ onCreatePool }: PoolListEmptyStateProps) {
  return (
    <Panel decorative>
      <div className="py-10 text-center space-y-2">
        <Layers className="h-8 w-8 mx-auto text-ink-subtle" aria-hidden="true" />
        <div className="text-sm font-medium text-ink-primary">暂未配置号池分组</div>
        <p className="text-xs text-ink-muted max-w-md mx-auto">
          可将多个 OAuth 或 Service Account
          账号编入同一个号池并绑定到共享盘，实现单号独立限流、全量拉树时间分片并发加速及 429/403
          自动故障切换。
        </p>
        <div className="pt-2">
          <button type="button" onClick={onCreatePool} className={btnPrimaryCls}>
            <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 创建第一个号池
          </button>
        </div>
      </div>
    </Panel>
  );
}
