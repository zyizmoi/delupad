/** The few values that change when the site moves or the beta opens. */
export const site = {
  name: "Delupad",
  /** Public address of the site, with no trailing slash. Used for the canonical link and the share picture. Empty when unknown: the absolute tags (canonical, og:url, og:image) are then left out. */
  url: "https://beta.example.com",
  /** Where the beta download lives. Empty while the beta is internal; set it and a "Download the beta" button appears under the platform table. */
  betaUrl: "",
  title: "Delupad. The writing app that asks questions.",
  description:
    "Delupad is a writing app with a reader built in. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account.",
} as const;

/** Where the page counts anonymous clicks (POST /e, worker/index.ts). Anywhere else, such as a static preview, it sends nothing. */
export const clicks = {
  hosts: ["beta.example.com", "localhost:8787", "127.0.0.1:8787"],
} as const;

export const beta = {
  open: site.betaUrl.length > 0,
  href: site.betaUrl,
} as const;

/** The platform line, word for word. The table shows it; screen readers also get it as the table's caption. */
export const platforms = "macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon.";

/** The rows of the platform table, in the order of the line above. */
export const platformRows = [
  { name: "macOS", icon: "apple", beta: true },
  { name: "Windows", icon: "windows", beta: true },
  { name: "Linux", icon: "linux", beta: true },
  { name: "Android", icon: "android", beta: true },
  { name: "iOS", icon: "apple", beta: false },
  { name: "Web", icon: "web", beta: false },
] as const;
