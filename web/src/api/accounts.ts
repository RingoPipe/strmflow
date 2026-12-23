import { accountsCoreApi } from './accounts/core';
import { accountsOAuthApi } from './accounts/oauth';
import { accountPoolsApi } from './accounts/pools';
import { saProvisionApi } from './accounts/saProvision';

export const accountsApi = {
  ...accountsOAuthApi,
  ...accountsCoreApi,
  ...accountPoolsApi,
  ...saProvisionApi,
};
