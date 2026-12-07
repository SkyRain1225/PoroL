export function SkillOverlay() {
  // The button is 0..100. The margins (30 on the sides and bottom, 95 above) match
  // `window_rect` in `src-tauri/src/skill_overlay.rs`, which sizes the native window.
  // Glow and arrow are separate layers so animating them does not redraw the blur.
  const layer = { viewBox: "-30 -95 160 225", preserveAspectRatio: "none" };
  return (
    <div className="skill-overlay" aria-hidden="true">
      <svg className="skill-overlay-glow" {...layer}>
        <defs>
          <filter id="skill-overlay-blur" x="-60%" y="-60%" width="220%" height="220%">
            <feGaussianBlur stdDeviation="10" />
          </filter>
          {/* Cuts the button itself out so the glow only shows around it. */}
          <mask id="skill-overlay-outside" maskUnits="userSpaceOnUse" x="-40" y="-40" width="180" height="180">
            <rect x="-40" y="-40" width="180" height="180" fill="#fff" />
            <rect x="0" y="0" width="100" height="100" rx="6" fill="#000" />
          </mask>
        </defs>
        <g mask="url(#skill-overlay-outside)">
          <rect x="-11" y="-11" width="122" height="122" rx="16" filter="url(#skill-overlay-blur)" />
        </g>
      </svg>
      <svg className="skill-overlay-arrow" {...layer}>
        <path d="M35 -18.5L65 -18.5L50 0Z" />
      </svg>
    </div>
  );
}
