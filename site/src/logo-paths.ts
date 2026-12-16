// The Delupad mark's paths (design/logo), in its 28..228 box. Fills come from the .logo__* rules.
export const logoPaths = [
  { part: "pad", d: "M74 28 H164 L228 92 V182 A46 46 0 0 1 182 228 H74 A46 46 0 0 1 28 182 V74 A46 46 0 0 1 74 28 Z" },
  { part: "fold", d: "M164 28 L228 92 H182 A18 18 0 0 1 164 74 Z" },
  { part: "eyes", d: "M63 120 A30 30 0 0 0 123 120 A8 8 0 0 0 107 120 A14 14 0 0 1 79 120 A8 8 0 0 0 63 120 Z M133 120 A30 30 0 0 0 193 120 A8 8 0 0 0 177 120 A14 14 0 0 1 149 120 A8 8 0 0 0 133 120 Z" },
  { part: "mouth", d: "M117 180 A11 12 0 1 0 139 180 A11 12 0 1 0 117 180 Z" },
] as const;
export const logoViewBox = "28 28 200 200";
