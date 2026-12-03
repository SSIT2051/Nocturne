export function Logo({ size = 34 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 40 40"
      fill="none"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="nocturne-logo" x1="0" y1="0" x2="40" y2="40">
          <stop stopColor="#d8ccff" />
          <stop offset="0.55" stopColor="#8b5cf6" />
          <stop offset="1" stopColor="#22d3ee" />
        </linearGradient>
      </defs>
      <circle
        cx="20"
        cy="20"
        r="15.2"
        stroke="url(#nocturne-logo)"
        strokeWidth="1.1"
        opacity="0.45"
      />
      <circle
        cx="20"
        cy="20"
        r="18.4"
        stroke="url(#nocturne-logo)"
        strokeWidth="0.6"
        opacity="0.18"
      />
      <path
        d="M25.6 8.6a12.6 12.6 0 1 0 0 22.8 14.6 14.6 0 0 1 0-22.8Z"
        fill="url(#nocturne-logo)"
      />
      <circle cx="31" cy="10.6" r="2.1" fill="#67e8f9" />
      <circle cx="31" cy="10.6" r="4.6" fill="#67e8f9" opacity="0.16" />
    </svg>
  );
}
