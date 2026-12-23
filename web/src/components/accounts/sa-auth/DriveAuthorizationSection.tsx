import { PoolModalDriveAuthorization } from './PoolModalDriveAuthorization';
import { WizardDriveAuthorization } from './WizardDriveAuthorization';
import { useSaAuthContext } from './saAuthContext';

export function DriveAuthorizationSection() {
  const { variant } = useSaAuthContext();

  if (variant === 'pool_modal') {
    return <PoolModalDriveAuthorization />;
  }

  return <WizardDriveAuthorization />;
}
