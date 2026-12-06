//! Glyph paths of the Controls page, in the same 24-unit filled style as the shell's icons. The Wi-Fi fan and the lock
//! are drawn from explicit arcs; the others follow the usual Material shapes.

/// Wi-Fi: a dot and three arcs of a fan opening upward, centred at (12, 19).
pub const WIFI: &str = "M9.5 19a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0z\
M6.697 13.697A7.5 7.5 0 0 1 17.303 13.697L15.182 15.818A4.5 4.5 0 0 0 8.818 15.818Z\
M3.161 10.161A12.5 12.5 0 0 1 20.839 10.161L18.718 12.282A9.5 9.5 0 0 0 5.282 12.282Z\
M-0.374 6.626A17.5 17.5 0 0 1 24.374 6.626L22.253 8.747A14.5 14.5 0 0 0 1.747 8.747Z";

/// Lock: a body with an arched shackle.
pub const LOCK: &str = "M7 11h10a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2z\
M8.5 11V8a3.5 3.5 0 0 1 7 0v3h-2V8a1.5 1.5 0 0 0-3 0v3z";

/// Power button: a ring open at the top with a stem.
pub const POWER: &str = "M13 3h-2v10h2V3zm4.83 2.17l-1.42 1.42C17.99 7.86 19 9.81 19 12c0 3.87-3.13 7-7 7s-7-3.13-7-7c0-2.19 1.01-4.14 2.58-5.42L6.17 5.17C4.23 6.82 3 9.26 3 12c0 4.97 4.03 9 9 9s9-4.03 9-9c0-2.74-1.23-5.18-3.17-6.83z";

/// Restart: a circular arrow.
pub const RESTART: &str = "M12 5V1L7 6l5 5V7c3.31 0 6 2.69 6 6s-2.69 6-6 6-6-2.69-6-6H4c0 4.42 3.58 8 8 8s8-3.58 8-8-3.58-8-8-8z";

/// Sleep and dark theme: a crescent.
pub const MOON: &str = "M10 2c-1.82 0-3.53.5-5 1.35C7.99 5.08 10 8.3 10 12s-2.01 6.92-5 8.65C6.47 21.5 8.18 22 10 22c5.52 0 10-4.48 10-10S15.52 2 10 2z";
