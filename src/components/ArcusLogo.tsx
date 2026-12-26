export function ArcusLogo({ className = 'h-7 w-7' }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 36 36"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      <path
        d="M18 4L5.5 29.5H10.8L18 14.2L25.2 29.5H30.5L18 4Z"
        fill="#06C8C8"
      />
      <path
        d="M8.5 24.5C13.8 19.6 22.2 19.6 27.5 24.5"
        stroke="#0E1015"
        strokeWidth="2.4"
        strokeLinecap="round"
      />
      <path
        d="M7.5 24.5C13.2 19.2 22.8 19.2 28.5 24.5"
        stroke="#2DD4BF"
        strokeWidth="1.6"
        strokeLinecap="round"
      />
    </svg>
  );
}
