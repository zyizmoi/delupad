/** The few values that change when the site moves or the beta opens. */
export const site = {
  name: "Delupad",
  /** Public address of the site, with no trailing slash. Used for the canonical link and the share picture. Empty when unknown: the absolute tags (canonical, og:url, og:image) are then left out. */
  url: "https://beta.example.com",
  /** Where the beta download lives. Empty while the beta is closed; set it and a "Download the beta" button appears under the platform table. */
  betaUrl: "",
  /** The local model line only ("or a local model on your computer"). The "No LLM required" lines by the question chips are always true (the on-device embeddings model) and are not gated. Must match what the app ships: true only while the shipped build offers its local model. */
  localAi: false,
  title: "Delupad. The writing app that asks questions.",
  description:
    "Delupad is a writing app with a reader that pushes back. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account.",
} as const;

/** Where the page counts anonymous clicks (POST /e, worker/index.ts). Anywhere else, such as a static preview, it sends nothing. */
export const clicks = {
  hosts: ["beta.example.com", "localhost:8787", "127.0.0.1:8787"],
} as const;

/** The local AI wording switch (see `site.localAi`): true shows it, false removes it cleanly. */
export const localAi = site.localAi;

export const beta = {
  open: site.betaUrl.length > 0,
  href: site.betaUrl,
} as const;

/** The table's caption, for screen readers: the table itself says which platforms are in the closed beta. */
export const platforms = "Where Delupad runs";

/** The rows of the platform table, in the order of the line above. */
export const platformRows = [
  { name: "macOS", icon: "apple", beta: true },
  { name: "Linux", icon: "linux", beta: true },
  { name: "Android", icon: "android", beta: true },
  { name: "Windows", icon: "windows", beta: false },
  { name: "iOS", icon: "apple", beta: false },
  { name: "Web", icon: "web", beta: false },
] as const;
