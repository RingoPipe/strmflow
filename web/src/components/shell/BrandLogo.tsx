import { memo, useId } from 'react';

interface BrandLogoProps {
  className?: string;
}

export const BrandLogo = memo(function BrandLogo({ className = 'h-8 w-8' }: BrandLogoProps) {
  const uid = useId();
  const bgId = `${uid}-bg`;
  const glowId = `${uid}-glow`;
  const ribbonId = `${uid}-ribbon`;
  const playId = `${uid}-play`;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 64 64"
      fill="none"
      aria-hidden="true"
      className={`shrink-0 rounded-lg shadow-sm shadow-blue-600/25 ${className}`}
    >
      <defs>
        <linearGradient id={bgId} x1="6" y1="4" x2="58" y2="60" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#1e40af" />
          <stop offset="50%" stopColor="#2563eb" />
          <stop offset="100%" stopColor="#06b6d4" />
        </linearGradient>
        <radialGradient id={glowId} cx="18" cy="14" r="38" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#67e8f9" stopOpacity="0.34" />
          <stop offset="100%" stopColor="#67e8f9" stopOpacity="0" />
        </radialGradient>
        <linearGradient
          id={ribbonId}
          x1="12"
          y1="18"
          x2="52"
          y2="48"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#e0f2fe" stopOpacity="0.9" />
          <stop offset="100%" stopColor="#67e8f9" stopOpacity="0.35" />
        </linearGradient>
        <linearGradient id={playId} x1="25" y1="19" x2="47" y2="43" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" />
          <stop offset="100%" stopColor="#dbeafe" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="60" height="60" rx="16" fill={`url(#${bgId})`} />
      <rect x="2" y="2" width="60" height="60" rx="16" fill={`url(#${glowId})`} />
      <rect
        x="2.75"
        y="2.75"
        width="58.5"
        height="58.5"
        rx="15.25"
        stroke="#ffffff"
        strokeOpacity="0.22"
        strokeWidth="1.5"
      />
      <path
        d="M14 23.5C21.5 14.5 34.5 14.5 44 21.5"
        stroke={`url(#${ribbonId})`}
        strokeWidth="4.2"
        strokeLinecap="round"
        opacity="0.62"
      />
      <path
        d="M20 45C30 51.2 43 49.6 50.5 40.5"
        stroke={`url(#${ribbonId})`}
        strokeWidth="4.2"
        strokeLinecap="round"
        opacity="0.78"
      />
      <circle cx="17.5" cy="32" r="3.4" fill="#bae6fd" />
      <path
        d="M25.5 22.2C25.5 19.9 28 18.5 30 19.6L45.8 29C47.7 30.2 47.7 33 45.8 34.1L30 43.4C28 44.6 25.5 43.1 25.5 40.8V22.2Z"
        fill={`url(#${playId})`}
      />
    </svg>
  );
});
