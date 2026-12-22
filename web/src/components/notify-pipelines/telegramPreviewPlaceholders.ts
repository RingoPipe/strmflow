function encodeSvgDataUri(svg: string): string {
  return `data:image/svg+xml;charset=UTF-8,${encodeURIComponent(svg.trim())}`;
}

export const FRIEREN_BACKDROP_DATA_URI = encodeSvgDataUri(`
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width="1280" height="720">
  <rect width="1280" height="720" fill="#1b2638"/>
  <rect x="0" y="0" width="1280" height="720" fill="#233249" opacity="0.55"/>
  <circle cx="980" cy="210" r="190" fill="#2f4562" opacity="0.55"/>
  <circle cx="980" cy="210" r="118" fill="#3d5a7a" opacity="0.45"/>
  <rect x="920" y="150" width="120" height="120" rx="22" transform="rotate(45 980 210)" fill="#dbeafe" opacity="0.16"/>
  <path d="M0 540 L310 420 L590 500 L930 370 L1280 485 L1280 720 L0 720 Z" fill="#131c2b" opacity="0.78"/>
  <path d="M0 610 L390 495 L740 570 L1080 465 L1280 545 L1280 720 L0 720 Z" fill="#0f1724" opacity="0.92"/>
  <rect x="64" y="56" width="126" height="36" rx="18" fill="#ffffff" opacity="0.14"/>
  <text x="127" y="80" text-anchor="middle" fill="#e2e8f0" font-family="Inter, sans-serif" font-size="16" font-weight="600" letter-spacing="1.6">BACKDROP</text>
  <text x="64" y="592" fill="#f8fafc" font-family="Inter, sans-serif" font-size="44" font-weight="700">葬送的芙莉莲</text>
  <text x="64" y="638" fill="#cbd5e1" font-family="Inter, sans-serif" font-size="22" font-weight="500">Emby Media Preview · 16:9 Offline Placeholder</text>
</svg>
`);

export const SUZUME_BACKDROP_DATA_URI = encodeSvgDataUri(`
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width="1280" height="720">
  <rect width="1280" height="720" fill="#172c2a"/>
  <circle cx="960" cy="230" r="185" fill="#234843" opacity="0.6"/>
  <rect x="900" y="170" width="120" height="120" rx="20" transform="rotate(45 960 230)" fill="#a7f3d0" opacity="0.18"/>
  <path d="M0 545 L350 430 L680 515 L1010 385 L1280 490 L1280 720 L0 720 Z" fill="#10201f" opacity="0.82"/>
  <path d="M0 615 L440 505 L820 575 L1120 480 L1280 540 L1280 720 L0 720 Z" fill="#0b1716" opacity="0.92"/>
  <rect x="64" y="56" width="126" height="36" rx="18" fill="#ffffff" opacity="0.14"/>
  <text x="127" y="80" text-anchor="middle" fill="#d1fae5" font-family="Inter, sans-serif" font-size="16" font-weight="600" letter-spacing="1.6">BACKDROP</text>
  <text x="64" y="592" fill="#f8fafc" font-family="Inter, sans-serif" font-size="44" font-weight="700">铃芽之旅</text>
  <text x="64" y="638" fill="#a7f3d0" font-family="Inter, sans-serif" font-size="22" font-weight="500">Emby Movie Preview · 16:9 Offline Placeholder</text>
</svg>
`);

export const FRIEREN_POSTER_DATA_URI = encodeSvgDataUri(`
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 780 1170" width="780" height="1170">
  <rect width="780" height="1170" fill="#1b2638"/>
  <circle cx="545" cy="300" r="195" fill="#2d4360" opacity="0.6"/>
  <rect x="470" y="225" width="150" height="150" rx="28" transform="rotate(45 545 300)" fill="#dbeafe" opacity="0.18"/>
  <path d="M0 800 L260 680 L510 760 L780 650 L780 1170 L0 1170 Z" fill="#121b29" opacity="0.86"/>
  <rect x="52" y="54" width="118" height="38" rx="19" fill="#ffffff" opacity="0.15"/>
  <text x="111" y="79" text-anchor="middle" fill="#e2e8f0" font-family="Inter, sans-serif" font-size="16" font-weight="600" letter-spacing="1.8">POSTER</text>
  <text x="52" y="990" fill="#f8fafc" font-family="Inter, sans-serif" font-size="52" font-weight="700">葬送的芙莉莲</text>
  <text x="52" y="1048" fill="#cbd5e1" font-family="Inter, sans-serif" font-size="24" font-weight="500">Emby Series · 2:3 Offline Artwork</text>
</svg>
`);

export const SUZUME_POSTER_DATA_URI = encodeSvgDataUri(`
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 780 1170" width="780" height="1170">
  <rect width="780" height="1170" fill="#172c2a"/>
  <circle cx="545" cy="300" r="195" fill="#234843" opacity="0.62"/>
  <rect x="470" y="225" width="150" height="150" rx="28" transform="rotate(45 545 300)" fill="#a7f3d0" opacity="0.2"/>
  <path d="M0 805 L270 695 L520 770 L780 660 L780 1170 L0 1170 Z" fill="#0e1e1d" opacity="0.88"/>
  <rect x="52" y="54" width="118" height="38" rx="19" fill="#ffffff" opacity="0.15"/>
  <text x="111" y="79" text-anchor="middle" fill="#d1fae5" font-family="Inter, sans-serif" font-size="16" font-weight="600" letter-spacing="1.8">POSTER</text>
  <text x="52" y="990" fill="#f8fafc" font-family="Inter, sans-serif" font-size="52" font-weight="700">铃芽之旅</text>
  <text x="52" y="1048" fill="#a7f3d0" font-family="Inter, sans-serif" font-size="24" font-weight="500">Emby Movie · 2:3 Offline Artwork</text>
</svg>
`);
