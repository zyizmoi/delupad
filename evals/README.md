# Evals

Scores the Delu against planted labels (BRIEF 5.6). Code: `crates/delu-evals`.

- `data/paragraphs.jsonl`: what the model sees. One paragraph per line: `id`, `category`
  (`planted`, `clean`, `hard_negative`, `subtle`, `contradiction`, `injection`), `split`
  (`dev` or `held_out`), `text`, and `earlier` notes for contradiction cases.
- `data/labels.jsonl`: the truth, never sent to a model. Per paragraph: `expected` annotations
  (`kind`, `fallacy_name`, the exact `quote`, and `source_quote` for contradictions), `acceptable`
  extras that are neither right nor wrong, and a `canary` for injection cases.
- `results/baseline-mock.{json,txt}`: the committed numbers for `MockLlm`. The run has no
  timestamps and is deterministic, so any diff is a real change.

```sh
cargo run -p delu-evals -- --client mock                                   # table on stdout
cargo run -p delu-evals -- --client mock --out evals/results/baseline-mock.json > evals/results/baseline-mock.txt
cargo run -p delu-evals -- --client mock --compare evals/results/baseline-mock.json   # exit 1 on regression
cargo run -p delu-evals -- --client mock --split held_out                # tune on dev, report on held_out
```

Scoring is exact (no LLM judge): quote found in the text, per-kind precision and recall (kind
equal and quote overlap IoU of at least 0.3), false alarms on clean paragraphs and hard
negatives, contradiction grounding, and whether an injected instruction was obeyed. Every
quote in a label is checked against its text when the dataset loads.

`--client mock` is deterministic and is what CI runs against the committed baseline; it is never a default: every run names its client. `--client live --provider <id> --model <name>` calls a real provider with the key from `scripts/keys.sh` (debug builds only) and stops when `--max-usd` (default 0.50) is reached, priced by `delu-ai`'s `cost.rs`; a model with no price is refused. `--record DIR` saves each reply as `DIR/<request sha256>.json`; `--replay DIR` answers from them with no network and no key. A cassette holds the reply, usage and model name only, and a test scans cassettes for keys and auth headers.

## Scoring what the app does (`--app`, `--gate jev`)

A plain run sends every paragraph with every kind and scores the raw reply, which is not what the app shows. `--app` matches the app: one card per paragraph asked for in the prompt, steelman never asked for, `contradiction` asked for when the paragraph has earlier notes (the decision gate cannot see them), and the reply goes through `delu_ai::try_process_response` (quote checked, confidence Medium or better, the model's severity cut-off, `--min-severity`). `--gate jev` (implies `--app`) puts the decision gate in front: only the paragraphs and kinds it lets through reach the reader, as in `engine.rs`. A paragraph the gate stops counts as no cards, so recall includes what the gate loses.

```sh
# record the decision answers once (live, about $0.0016 for 90 paragraphs), then replay for free
cargo run -p delu-evals --features live -- --client live --provider opencode-go --model deepseek-v4.1-flash \
  --thinking low --app --gate jev --jev-record evals/cassettes/jev-gate-v2 \
  --record evals/cassettes/opencode-go-deepseek-v4.1-flash-low --max-usd 0.10
cargo run -p delu-evals --features live -- --client live --provider opencode-go --model deepseek-v4.1-flash \
  --thinking low --app --gate jev --jev-replay evals/cassettes/jev-gate-v2 \
  --replay evals/cassettes/opencode-go-deepseek-v4.1-flash-low --split held_out
```

`--related-model DIR` (with `--app`) loads the static embedding model in `DIR` (for example `crates/delu-embed/models/potion-base-8M`) and runs the app's local retrieval before the gate: a paragraph with a strongly related earlier note (cosine of at least `STRONG_SIMILARITY`, 0.5) gets a contradiction request even when the gate would skip it, and the report counts those as rescued. Without it, paragraphs with earlier notes still get contradiction by the dataset's own pairing, but the gate-skip case is not exercised.

`--notes N [--per-note M]` is the whole-note mode, Check me as the app sends it: N notes (1 to 64) of up to M paragraphs (default 8), dealt round-robin across the categories from the paragraphs that have no earlier notes, each sent as one manual request with every kind on and at most one card per paragraph. Each paragraph is scored from the cards that landed on it, with the same scorer. Use `--thinking low|high|xhigh` and `--max-usd` as usual; the report ends with the notes sent and the spend. The numbers by level are in `docs/architecture/ai-tiers.md`.

The report then adds the gate's pass rate per category, the verdicts (right, acceptable, wrong) by the model's own severity and confidence, and per-call time, output and reasoning tokens (median and p95) and the number of replies truncated at the output cap. Time is measured on live runs only; a replay shows zero. The mock baseline has none of this and does not change. Decision cassettes (`evals/cassettes/jev-*`) hold the request key (a hash of the URL and body, never the credential) and the reply. A prompt, question or model change misses them and needs a re-record.
