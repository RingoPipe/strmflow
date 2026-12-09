import { accountsApi } from './api/accounts';
import { authApi } from './api/auth';
import { drivesApi } from './api/drives';
import { fileManagerApi } from './api/filemanager';
import { integrationsApi } from './api/integrations';
import { logsApi } from './api/logs';
import { tasksApi } from './api/tasks';
import { workflowsApi } from './api/workflows';

export {
  ApiError,
  isAbortError,
  purgeLegacyStoredToken,
  req,
  type ApiRequestOptions,
} from './api/client';

export {
  accountsApi,
  authApi,
  drivesApi,
  fileManagerApi,
  integrationsApi,
  logsApi,
  tasksApi,
  workflowsApi,
};

export const api = {
  ...authApi,
  ...accountsApi,
  ...drivesApi,
  ...tasksApi,
  ...workflowsApi,
  ...integrationsApi,
  ...logsApi,
  ...fileManagerApi,
};
