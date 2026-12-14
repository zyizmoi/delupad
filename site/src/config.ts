/** The few values that change when the site moves or the beta opens. */
export const site = {
  name: "Delupad",
  /** Public address of the site, with no trailing slash. Used for the canonical link and the share picture. Empty until it has one. */
  url: "",
  /**
   * Where the beta download lives. While this is empty the page says the beta is invite-only and sends
   * readers to the beta notes (/beta/). Set it and every beta button becomes "Download the beta".
   */
  betaUrl: "",
  /** Optional address for invite requests. When set, the beta notes page adds an "Ask for an invite" link. */
  inviteEmail: "",
  title: "Delupad. The writing app that asks questions.",
  description:
    "Delupad is a writing app with a reader built in. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account.",
} as const;

export const beta = {
  open: site.betaUrl.length > 0,
  href: site.betaUrl.length > 0 ? site.betaUrl : "/beta/",
  label: site.betaUrl.length > 0 ? "Download the beta" : "Read the beta notes",
} as const;

/** The platform line, word for word. */
export const platforms = "macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon.";
