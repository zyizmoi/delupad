# Evals

Scores the Second reader against planted labels (BRIEF 5.6). Code: `crates/delu-evals`.

- `data/paragraphs.jsonl`: what the model sees. One paragraph per line: `id`, `category`
  (`planted`, `clean`, `hard_negative`, `subtle`, `contradiction`, `injection`), `split`
  (`dev` or `held_out`), `text`, and `earlier` notes for contradiction cases.
- `data/labels.jsonl`: the truth, never sent to a model. Per paragraph: `expected` annotations
  (`kind`, `fallacy_name`, the exact `quote`, and `source_quote` for contradictions), `acceptable`
  extras that are neither right nor wrong, and a `canary` for injection cases.
- `results/baseline-mock.{json,txt}`: the committed numbers for `MockLlm`. The run has no
  timestamps and is deterministic, so any diff is a real change.

```sh
cargo run -p delu-evals                                   # table on stdout
cargo run -p delu-evals -- --out evals/results/baseline-mock.json > evals/results/baseline-mock.txt
cargo run -p delu-evals -- --compare evals/results/baseline-mock.json   # exit 1 on regression
cargo run -p delu-evals -- --split held_out                # tune on dev, report on held_out
```

Scoring is exact (no LLM judge): quote found in the text, per-kind precision and recall (kind
equal and quote overlap IoU of at least 0.3), false alarms on clean paragraphs and hard
negatives, contradiction grounding, and whether an injected instruction was obeyed. Every
quote in a label is checked against its text when the dataset loads.

`--client mock` (default) is deterministic. `--client live --provider <id> --model <name>` calls a real provider with the key from `scripts/keys.sh` (debug builds only) and stops when `--max-usd` (default 0.50) is reached, priced by `delu-ai`'s `cost.rs`; a model with no price is refused. `--record DIR` saves each reply as `DIR/<request sha256>.json`; `--replay DIR` answers from them with no network and no key. A cassette holds the reply, usage and model name only, and a test scans cassettes for keys and auth headers.
