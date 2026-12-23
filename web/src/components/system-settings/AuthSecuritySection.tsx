import type { AppConfig } from '../../types/config';
import type { BrandIconId } from '../shell/brandIcons';
import { AuthCredentialsFields } from './auth-security/AuthCredentialsFields';
import { BrandIconSelectorRow } from './auth-security/BrandIconSelectorRow';
import { ThemeAppearanceRow } from './auth-security/ThemeAppearanceRow';

interface AuthSecuritySectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function AuthSecuritySection({ draft, onChange }: AuthSecuritySectionProps) {
  const handleSelectBrandIcon = (iconId: BrandIconId) => {
    onChange({
      ...draft,
      server: {
        ...draft.server,
        brand_icon: iconId,
      },
    });
  };

  return (
    <div className="max-w-2xl space-y-1">
      <ThemeAppearanceRow />
      <BrandIconSelectorRow brandIcon={draft.server.brand_icon} onSelect={handleSelectBrandIcon} />
      <AuthCredentialsFields draft={draft} onChange={onChange} />
    </div>
  );
}
