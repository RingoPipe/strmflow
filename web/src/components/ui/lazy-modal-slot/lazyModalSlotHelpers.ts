export const DEFAULT_LOADING_DELAY_MS = 150;
export const DEFAULT_CONTEXT_DESCRIPTION = '当前页面状态已保留';
export const DEFAULT_MODAL_LOAD_ERROR_MESSAGE = '窗口模块加载发生未预期异常';

export function formatModalLoadError(error: unknown): string {
  if (error instanceof Error) {
    return error.message || DEFAULT_MODAL_LOAD_ERROR_MESSAGE;
  }
  return String(error || DEFAULT_MODAL_LOAD_ERROR_MESSAGE);
}
