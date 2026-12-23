import { createRetryableLazy } from '../../shell/retryableLazy';

export const taskScheduleTabLoader = createRetryableLazy(() =>
  import('../TaskScheduleTab').then((m) => ({ default: m.TaskScheduleTab }))
);
export const taskStrmTabLoader = createRetryableLazy(() =>
  import('../TaskStrmTab').then((m) => ({ default: m.TaskStrmTab }))
);
export const taskFilterTabLoader = createRetryableLazy(() =>
  import('../TaskFilterTab').then((m) => ({ default: m.TaskFilterTab }))
);
export const taskMetaTabLoader = createRetryableLazy(() =>
  import('../TaskMetaTab').then((m) => ({ default: m.TaskMetaTab }))
);
export const taskCleanTabLoader = createRetryableLazy(() =>
  import('../TaskCleanTab').then((m) => ({ default: m.TaskCleanTab }))
);
