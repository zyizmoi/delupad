//! `delu-evals`: run the eval dataset against a client, print a table, write JSON.
//!
//! ```text
//! cargo run -p delu-evals -- [--client mock] [--split all|dev|held_out]
//!     [--data DIR] [--out report.json] [--compare baseline.json] [--tolerance 0.02]
//! ```
//!
//! Exit status: 0 on success, 1 when `--compare` finds a regression, 2 on a usage or file error.
//! The report has no timestamps, so a run against the mock is the same every time.
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    cli::main()
}

#[cfg(not(target_arch = "wasm32"))]
mod cli {
    use std::path::PathBuf;
    use std::process::ExitCode;

    use delu_ai::{MockLlm, ModelRef, ProviderKind};
    use delu_evals::{Dataset, Report, RunConfig, Split, run};

    const USAGE: &str = "usage: delu-evals [--client mock] [--split all|dev|held_out] [--data DIR]
                  [--out report.json] [--compare baseline.json] [--tolerance 0.02]";

    #[derive(Debug, thiserror::Error)]
    enum CliError {
        #[error("{0}\n{USAGE}")]
        Usage(String),
        #[error("{path}: {source}")]
        Io {
            path: String,
            source: std::io::Error,
        },
        #[error("{0}")]
        Data(#[from] delu_evals::DatasetError),
        #[error("{path}: {source}")]
        Json {
            path: String,
            source: serde_json::Error,
        },
    }

    struct Args {
        client: String,
        split: Option<Split>,
        data: PathBuf,
        out: Option<PathBuf>,
        compare: Option<PathBuf>,
        tolerance: f64,
    }

    fn parse(mut it: impl Iterator<Item = String>) -> Result<Option<Args>, CliError> {
        let mut a = Args {
            client: "mock".into(),
            split: None,
            data: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../evals/data")),
            out: None,
            compare: None,
            tolerance: 0.02,
        };
        while let Some(flag) = it.next() {
            if flag == "--help" || flag == "-h" {
                println!("{USAGE}");
                return Ok(None);
            }
            let mut value = || {
                it.next()
                    .ok_or_else(|| CliError::Usage(format!("{flag} needs a value")))
            };
            match flag.as_str() {
                "--client" => a.client = value()?,
                "--data" => a.data = value()?.into(),
                "--out" => a.out = Some(value()?.into()),
                "--compare" => a.compare = Some(value()?.into()),
                "--split" => {
                    a.split = match value()?.as_str() {
                        "all" => None,
                        "dev" => Some(Split::Dev),
                        "held_out" => Some(Split::HeldOut),
                        other => return Err(CliError::Usage(format!("unknown split {other:?}"))),
                    };
                }
                "--tolerance" => {
                    let v = value()?;
                    a.tolerance = v
                        .parse::<f64>()
                        .ok()
                        .filter(|t| t.is_finite() && *t >= 0.0)
                        .ok_or_else(|| CliError::Usage(format!("bad tolerance {v:?}")))?;
                }
                other => return Err(CliError::Usage(format!("unknown option {other:?}"))),
            }
        }
        Ok(Some(a))
    }

    fn read(path: &std::path::Path) -> Result<String, CliError> {
        std::fs::read_to_string(path).map_err(|source| CliError::Io {
            path: path.display().to_string(),
            source,
        })
    }

    /// Runs the eval. Returns the report and the regressions found against the baseline.
    fn execute(a: &Args) -> Result<(Report, Vec<String>), CliError> {
        let data = Dataset::from_jsonl(
            &read(&a.data.join("paragraphs.jsonl"))?,
            &read(&a.data.join("labels.jsonl"))?,
        )?;
        let data = a.split.map_or(data.clone(), |s| data.only(s));
        let model = |name: &str| ModelRef {
            provider: ProviderKind::Ollama,
            model: name.into(),
        };
        let report = match a.client.as_str() {
            "mock" => futures::executor::block_on(run(
                &MockLlm::new(),
                &data,
                &RunConfig::new(model("mock")),
            )),
            other => {
                return Err(CliError::Usage(format!(
                    "unknown client {other:?}; only \"mock\" exists until cassette replay lands"
                )));
            }
        };
        let mut regressions = Vec::new();
        if let Some(path) = &a.compare {
            let baseline: Report =
                serde_json::from_str(&read(path)?).map_err(|source| CliError::Json {
                    path: path.display().to_string(),
                    source,
                })?;
            regressions = report.regressions(&baseline, a.tolerance);
        }
        Ok((report, regressions))
    }

    fn write_json(path: &std::path::Path, report: &Report) -> Result<(), CliError> {
        let json = |source| CliError::Json {
            path: path.display().to_string(),
            source,
        };
        let mut text = serde_json::to_string_pretty(report).map_err(json)?;
        text.push('\n');
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|source| CliError::Io {
                path: dir.display().to_string(),
                source,
            })?;
        }
        std::fs::write(path, text).map_err(|source| CliError::Io {
            path: path.display().to_string(),
            source,
        })
    }

    pub(super) fn main() -> ExitCode {
        let args = match parse(std::env::args().skip(1)) {
            Ok(Some(a)) => a,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        };
        let result = execute(&args).and_then(|(report, regressions)| {
            println!("{report}");
            if let Some(out) = &args.out {
                write_json(out, &report)?;
            }
            Ok(regressions)
        });
        match result {
            Ok(regressions) if regressions.is_empty() => ExitCode::SUCCESS,
            Ok(regressions) => {
                eprintln!("\nRegressions against the baseline:");
                for r in regressions {
                    eprintln!("  {r}");
                }
                ExitCode::from(1)
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn args(list: &[&str]) -> Result<Option<Args>, CliError> {
            parse(list.iter().map(|s| (*s).to_owned()))
        }

        #[test]
        fn defaults_and_flags() {
            let a = args(&[]).unwrap().unwrap();
            assert_eq!(
                (a.client.as_str(), a.split, a.tolerance),
                ("mock", None, 0.02)
            );
            let a = args(&[
                "--split",
                "held_out",
                "--out",
                "x.json",
                "--tolerance",
                "0.1",
            ])
            .unwrap()
            .unwrap();
            assert_eq!(a.split, Some(Split::HeldOut));
            assert_eq!(a.out, Some(PathBuf::from("x.json")));
            assert_eq!(a.tolerance, 0.1);
        }

        #[test]
        fn bad_input_is_a_usage_error() {
            for bad in [
                &["--split", "nope"][..],
                &["--tolerance", "-1"],
                &["--tolerance", "abc"],
                &["--out"],
                &["--wat"],
            ] {
                assert!(matches!(args(bad), Err(CliError::Usage(_))), "{bad:?}");
            }
            assert!(args(&["--help"]).unwrap().is_none());
        }

        #[test]
        fn an_unknown_client_is_refused() {
            let a = Args {
                client: "gpt".into(),
                split: None,
                data: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../evals/data")),
                out: None,
                compare: None,
                tolerance: 0.0,
            };
            assert!(matches!(execute(&a), Err(CliError::Usage(m)) if m.contains("gpt")));
        }
    }
}
