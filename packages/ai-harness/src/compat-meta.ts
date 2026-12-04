/**
 * Chat-completions endpoints behind the generic OpenAI-compatible provider (Vercel AI Gateway,
 * OpenCode Go, custom servers) report cache writes in `usage.prompt_tokens_details.cache_write_tokens`
 * (Anthropic-style `cache_creation_input_tokens` on some). The SDK provider reads only the cached
 * (read) count, so without this the writes would be counted as fresh input. The extractor copies
 * the figure into `providerMetadata.openaiCompatible.cacheWriteTokens` for `mapUsage`.
 */
type Json = Record<string, unknown>;

const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);

export function cacheWriteOf(body: unknown): number {
  const usage = (body as Json | null | undefined)?.usage as Json | undefined;
  const details = usage?.prompt_tokens_details as Json | undefined;
  return num(details?.cache_write_tokens) || num(usage?.cache_creation_input_tokens);
}

const meta = (n: number) => (n > 0 ? { openaiCompatible: { cacheWriteTokens: n } } : undefined);

export const cacheWriteExtractor = {
  extractMetadata: async ({ parsedBody }: { parsedBody: unknown }) => meta(cacheWriteOf(parsedBody)),
  createStreamExtractor: () => {
    let write = 0;
    return {
      processChunk(chunk: unknown) {
        write = Math.max(write, cacheWriteOf(chunk));
      },
      buildMetadata: () => meta(write),
    };
  },
};
