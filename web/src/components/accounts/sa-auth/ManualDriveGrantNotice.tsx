import { Users } from 'lucide-react';

export function ManualDriveGrantNotice() {
  return (
    <p className="text-xs text-ink-muted flex items-center gap-1.5">
      <Users className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span>未选共享盘管理员时跳过自动授权，完成后请手动将群组邮箱加入目标共享盘。</span>
    </p>
  );
}
