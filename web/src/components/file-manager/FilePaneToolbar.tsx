import { useFilePaneMeta, useFilePaneNavigation } from './context/filePaneContext';
import { ToolbarActions } from './toolbar/ToolbarActions';
import { ToolbarBreadcrumbBar } from './toolbar/ToolbarBreadcrumbBar';
import { ToolbarGdriveAccountBar } from './toolbar/ToolbarGdriveAccountBar';
import { ToolbarRootSelector } from './toolbar/ToolbarRootSelector';
import { ToolbarSearchFilter } from './toolbar/ToolbarSearchFilter';
import { ToolbarStatusBanners } from './toolbar/ToolbarStatusBanners';

export function FilePaneToolbar() {
  const { activeMedium, readOnly, isGdrive } = useFilePaneMeta();
  const { listing } = useFilePaneNavigation();

  return (
    <>
      <ToolbarRootSelector />

      {isGdrive && activeMedium && (
        <ToolbarGdriveAccountBar
          activeMedium={activeMedium}
          listing={listing}
          readOnly={readOnly}
        />
      )}

      <ToolbarBreadcrumbBar />

      <div className="flex flex-col items-stretch lg:flex-row lg:flex-wrap lg:items-center lg:justify-between gap-x-3 gap-y-2.5 px-3.5 py-2.5 border-b border-border-subtle bg-surface-subtle/40">
        <ToolbarSearchFilter />
        <ToolbarActions />
      </div>

      <ToolbarStatusBanners />
    </>
  );
}
