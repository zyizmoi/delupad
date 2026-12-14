// The link preview picture, written to dist/og.png at build time (src/og/share.ts draws it).
import type { APIRoute } from "astro";
import { sharePng } from "../og/share";

export const GET: APIRoute = async () =>
  new Response(new Uint8Array(await sharePng()), { headers: { "Content-Type": "image/png" } });
