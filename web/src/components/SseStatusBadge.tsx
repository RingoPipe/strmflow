import { useSseConnected } from '../stores/sseLogStore';
import { StatusDot } from './UiPrimitives';

export function SseStatusBadge() {
  const sseConnected = useSseConnected();
  return <StatusDot on={sseConnected} label={sseConnected ? 'SSE 实时流在线' : '连接中'} />;
}
