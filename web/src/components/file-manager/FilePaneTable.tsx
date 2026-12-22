import { useIsMobile } from '../../hooks/useMediaQuery';
import { FilePaneSelectionBar } from './FilePaneSelectionBar';
import { TableDesktopView } from './table/TableDesktopView';
import { TableDropBanner } from './table/TableDropBanner';
import { TableMobileView } from './table/TableMobileView';
import { useFilePaneTableVirtualizer } from './table/useFilePaneTableVirtualizer';

export function FilePaneTable() {
  const isMobile = useIsMobile();
  const { scrollContainerRef, virtualItems, paddingTop, paddingBottom, rowViewFlags, rowHandlers } =
    useFilePaneTableVirtualizer(isMobile);

  return (
    <>
      <div className="relative flex-1 min-w-0">
        <TableDropBanner />
        {isMobile ? (
          <TableMobileView
            scrollContainerRef={scrollContainerRef}
            virtualItems={virtualItems}
            paddingTop={paddingTop}
            paddingBottom={paddingBottom}
            rowViewFlags={rowViewFlags}
            rowHandlers={rowHandlers}
          />
        ) : (
          <TableDesktopView
            scrollContainerRef={scrollContainerRef}
            virtualItems={virtualItems}
            paddingTop={paddingTop}
            paddingBottom={paddingBottom}
            rowViewFlags={rowViewFlags}
            rowHandlers={rowHandlers}
          />
        )}
      </div>

      <FilePaneSelectionBar />
    </>
  );
}
