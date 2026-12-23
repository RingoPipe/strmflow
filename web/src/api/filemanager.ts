import { fileManagerArchiveApi } from './filemanager/archives';
import { fileManagerBrowseApi } from './filemanager/browse';
import { fileManagerContentApi } from './filemanager/content';
import { fileManagerMutationsApi } from './filemanager/mutations';
import { fileManagerWorkflowApi } from './filemanager/workflows';

export {
  FM_ARCHIVE_FORMATS,
  type FmArchiveFormat,
  type FmDownloadArchivePrepareResp,
} from './filemanager/archives';

export const fileManagerApi = {
  ...fileManagerBrowseApi,
  ...fileManagerMutationsApi,
  ...fileManagerContentApi,
  ...fileManagerArchiveApi,
  ...fileManagerWorkflowApi,
};
