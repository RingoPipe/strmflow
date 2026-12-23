import { BreadcrumbNav } from '../../ui/BreadcrumbNav';
import { compactTargetCls } from '../../ui/styles';
import {
  DEFAULT_BREADCRUMB_CLASS_NAME,
  mapBreadcrumbsToNavItems,
  type CloudTreeBreadcrumbsProps,
} from './types';

export function CloudTreeBreadcrumbs({
  breadcrumbs,
  onNavigate,
  className = DEFAULT_BREADCRUMB_CLASS_NAME,
}: CloudTreeBreadcrumbsProps) {
  return (
    <BreadcrumbNav
      className={className}
      buttonClassName={`${compactTargetCls} px-1 text-ink-info hover:underline font-medium`}
      items={mapBreadcrumbsToNavItems(breadcrumbs, onNavigate)}
    />
  );
}
