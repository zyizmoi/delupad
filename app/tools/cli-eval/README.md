# Evaluating `delu` with agents

Measures whether agents can use the CLI from its guide alone: each agent
gets `delu skill`, the seven tasks in `tasks.md` and a library of its own,
and `check.py` then reads what it left behind. Results and what changed
because of them are in [the retired design notes](../../the retired design notes#评估).

```sh
cargo build --release -p delu_cli
tools/cli-eval/build.sh /tmp/delu-eval/haiku/lib
```

Give each agent a wrapper so that it can only reach its own library:

```sh
printf '#!/bin/sh\nexport DELU_HOME=%s\nexec %s "$@"\n' /tmp/delu-eval/haiku/lib "$PWD/target/release/delu" > /tmp/delu-eval/haiku/delu
chmod +x /tmp/delu-eval/haiku/delu
```

Prompt each agent with `tasks.md`, giving the wrapper as DELU and a scratch
folder as WORKDIR. Ask for the final report the file describes. Then:

```sh
python3 tools/cli-eval/check.py /tmp/delu-eval/*/lib
```

The last check, mentions in task 7, is a bonus: the task asks only for a list of the new documents.
