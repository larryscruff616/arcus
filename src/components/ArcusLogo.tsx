import { useId } from 'react';

function NexusArm({
  leftId,
  rightId,
  wingId,
}: {
  leftId: string;
  rightId: string;
  wingId: string;
}) {
  return (
    <>
      {/* Main inward-pointing faceted chevron */}
      {/* Outer beveled rim / base */}
      <polygon
        points="19.2,3.0 32.0,14.0 44.8,3.0 44.8,8.6 39.3,13.7 39.3,16.8 32.0,23.2 24.7,16.8 24.7,13.7 19.2,8.6"
        fill="#0D9AA8"
      />
      {/* Left main bright aqua face */}
      <polygon
        points="20.4,5.4 32.0,15.3 32.0,21.0 26.0,15.9 26.0,12.9 20.4,7.9"
        fill={`url(#${leftId})`}
      />
      {/* Right main cyan face */}
      <polygon
        points="43.6,5.4 32.0,15.3 32.0,21.0 38.0,15.9 38.0,12.9 43.6,7.9"
        fill={`url(#${rightId})`}
      />
      {/* Top crisp aqua highlight bevel (flush with sharp outer tips) */}
      <polygon
        points="19.2,3.0 32.0,14.0 44.8,3.0 44.8,4.5 32.0,15.5 19.2,4.5"
        fill="#5CFFF8"
      />
      {/* Inner recessed V-facet bevel */}
      <polygon
        points="24.7,16.8 26.0,15.9 32.0,21.0 38.0,15.9 39.3,16.8 32.0,23.2"
        fill="#0B7E8C"
      />
      {/* Subtle bright center crease */}
      <polygon
        points="31.7,14.8 32.3,14.8 32.3,21.0 31.7,21.0"
        fill="#5CFFF8"
        fillOpacity="0.55"
      />

      {/* Left flanking diagonal tech-wing bar */}
      <polygon
        points="20.7,11.7 23.4,14.3 23.4,17.2 29.0,22.7 29.0,26.2 20.7,18.0"
        fill="#0B7E8C"
      />
      <polygon
        points="21.4,13.1 22.8,14.5 22.8,17.4 28.4,22.9 28.4,24.8 21.4,17.8"
        fill={`url(#${wingId})`}
      />
      <polygon
        points="20.7,11.7 23.4,14.3 23.4,17.2 29.0,22.7 29.0,23.7 22.6,17.5 22.6,14.6 20.7,12.8"
        fill="#26F0EA"
      />

      {/* Right flanking diagonal tech-wing bar */}
      <polygon
        points="43.3,11.7 40.6,14.3 40.6,17.2 35.0,22.7 35.0,26.2 43.3,18.0"
        fill="#0B7E8C"
      />
      <polygon
        points="42.6,13.1 41.2,14.5 41.2,17.4 35.6,22.9 35.6,24.8 42.6,17.8"
        fill={`url(#${wingId})`}
      />
      <polygon
        points="43.3,11.7 40.6,14.3 40.6,17.2 35.0,22.7 35.0,23.7 41.4,17.5 41.4,14.6 43.3,12.8"
        fill="#26F0EA"
      />
    </>
  );
}

export function ArcusLogo({ className = 'h-7 w-7' }: { className?: string }) {
  const uid = useId().replace(/:/g, '');
  const leftId = `arcus-nexus-left-${uid}`;
  const rightId = `arcus-nexus-right-${uid}`;
  const wingId = `arcus-nexus-wing-${uid}`;
  const starId = `arcus-nexus-star-${uid}`;
  const glowId = `arcus-nexus-glow-${uid}`;

  return (
    <svg
      viewBox="0 0 64 64"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={leftId} x1="20.4" y1="5.4" x2="32.0" y2="21.0" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#5CFFF8" />
          <stop offset="50%" stopColor="#26F0EA" />
          <stop offset="100%" stopColor="#06C8C8" />
        </linearGradient>
        <linearGradient id={rightId} x1="43.6" y1="5.4" x2="32.0" y2="21.0" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#26F0EA" />
          <stop offset="60%" stopColor="#06C8C8" />
          <stop offset="100%" stopColor="#0D9AA8" />
        </linearGradient>
        <linearGradient id={wingId} x1="0" y1="12" x2="0" y2="25" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#26F0EA" />
          <stop offset="100%" stopColor="#06C8C8" />
        </linearGradient>
        <radialGradient id={starId} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#5CFFF8" />
          <stop offset="60%" stopColor="#26F0EA" />
          <stop offset="100%" stopColor="#06C8C8" />
        </radialGradient>
        <radialGradient id={glowId} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#26F0EA" stopOpacity="0.45" />
          <stop offset="100%" stopColor="#06C8C8" stopOpacity="0" />
        </radialGradient>
      </defs>

      {/* 4 symmetrical inward-pointing faceted arms */}
      <g>
        <NexusArm leftId={leftId} rightId={rightId} wingId={wingId} />
      </g>
      <g transform="rotate(90 32 32)">
        <NexusArm leftId={leftId} rightId={rightId} wingId={wingId} />
      </g>
      <g transform="rotate(180 32 32)">
        <NexusArm leftId={leftId} rightId={rightId} wingId={wingId} />
      </g>
      <g transform="rotate(270 32 32)">
        <NexusArm leftId={leftId} rightId={rightId} wingId={wingId} />
      </g>

      {/* Subtle central glow + 4-point turquoise star */}
      <circle cx="32" cy="32" r="7.5" fill={`url(#${glowId})`} />
      <path
        d="M32 26.8 Q33.3 30.7 37.2 32 Q33.3 33.3 32 37.2 Q30.7 33.3 26.8 32 Q30.7 30.7 32 26.8 Z"
        fill={`url(#${starId})`}
      />
    </svg>
  );
}
