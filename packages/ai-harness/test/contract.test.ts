import { expect, test } from "bun:test";

import { makePlan } from "../src/plan";
import type { CompletionRequest } from "../src/types";
import fixture from "../fixtures/request.json";

// The same file is parsed and re-serialised by delu_ai (crates/delu-ai/src/harness.rs), so the
// two sides cannot drift apart without a test failing.
test("the shared request fixture is understood by the plan builder", () => {
  const req = fixture as unknown as CompletionRequest;
  const plan = makePlan(req, { api_key: "k" }, { fetch });
  expect(plan.breakpoints).toEqual(["one_hour", "one_hour"]);
  expect(plan.modelId).toBe("claude-haiku-5-5");
  expect(plan.schema).toBeDefined();
});
