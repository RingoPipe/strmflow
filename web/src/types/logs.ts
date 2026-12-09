export interface RealtimeLogEvent {
  id: number;
  timestamp: string;
  level: string;
  scope: string;
  message: string;
}
