import { Copy } from 'lucide-react';
import { ScrollableRegion } from '../../ui/ScrollableRegion';
import { btnSecondaryCls } from '../../ui/styles';

interface SystemUpdateManualCommandProps {
  manualCommand: string;
  onCopyCommand: () => void;
}

export function SystemUpdateManualCommand({
  manualCommand,
  onCopyCommand,
}: SystemUpdateManualCommandProps) {
  return (
    <div className="pt-3 border-t border-border-subtle space-y-2">
      <div className="flex items-center justify-between gap-2 text-xs text-ink-secondary">
        <span>
          宿主机一键升级命令（或在 compose.yaml 挂载 /var/run/docker.sock 开启面板直更）：
        </span>
        <button type="button" onClick={onCopyCommand} className={btnSecondaryCls}>
          <Copy aria-hidden="true" className="h-3 w-3" /> 复制命令
        </button>
      </div>
      <ScrollableRegion
        as="code"
        label="宿主机一键升级命令"
        className="block rounded-md border border-border-subtle bg-surface-card text-ink-primary px-3 py-2 text-[11px] font-mono overflow-x-auto"
      >
        {manualCommand}
      </ScrollableRegion>
    </div>
  );
}
