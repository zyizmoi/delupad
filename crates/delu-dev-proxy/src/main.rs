//! `delu-dev-proxy`: see the library docs. Run it with `cargo run -p delu-dev-proxy` (CONTRIBUTING, "Live AI in development").
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    cli::main()
}

#[cfg(not(target_arch = "wasm32"))]
mod cli {
    use std::process::ExitCode;
    use std::sync::Arc;

    use delu_dev_proxy::{DEFAULT_PORT, Guard, Proxy, Route, default_routes};

    const USAGE: &str = "usage: delu-dev-proxy [--port 8830] [--allow-port N]... [--service NAME]
                       [--upstream NAME=URL]... [--host IP] [--max-calls N]
  --allow-port   only pages on these localhost ports may call the proxy (the binary's default is any
                 localhost port; CONTRIBUTING passes 8791, the port `just web` serves on)
  --service      keychain service name (default delu-pad-dev; tests use a throwaway one)
  --upstream     send /NAME/... to URL instead of the real provider (tests, the fake server)
  --host IP      listen on one RFC 1918 local address instead of loopback (a VM on the NAT
                 network): only peers in its /24 may connect, every Origin is refused, and
                 --allow-port is not accepted with it
  --max-calls N  forward at most N requests upstream, then answer 429 (a live run's spend cap,
                 enforced here on the host that holds the key)";

    struct Args {
        port: u16,
        allow: Vec<u16>,
        service: Option<String>,
        upstream: Vec<(String, String)>,
        host: Option<std::net::Ipv4Addr>,
        max_calls: Option<usize>,
    }

    fn parse(mut it: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
        let mut a = Args {
            port: DEFAULT_PORT,
            allow: Vec::new(),
            service: None,
            upstream: Vec::new(),
            host: None,
            max_calls: None,
        };
        while let Some(flag) = it.next() {
            let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--help" | "-h" => {
                    println!("{USAGE}");
                    return Ok(None);
                }
                "--port" => a.port = value()?.parse().map_err(|_| "bad --port".to_owned())?,
                "--allow-port" => a.allow.push(
                    value()?
                        .parse()
                        .map_err(|_| "bad --allow-port".to_owned())?,
                ),
                "--service" => a.service = Some(value()?),
                "--max-calls" => {
                    a.max_calls = Some(
                        value()?
                            .parse()
                            .map_err(|_| "bad --max-calls (want a count)".to_owned())?,
                    );
                }
                "--upstream" => {
                    let v = value()?;
                    let (n, u) = v.split_once('=').ok_or("--upstream wants NAME=URL")?;
                    a.upstream
                        .push((n.to_owned(), u.trim_end_matches('/').to_owned()));
                }
                "--host" => {
                    let ip: std::net::Ipv4Addr = value()?
                        .parse()
                        .map_err(|_| "bad --host (want an IPv4 address)".to_owned())?;
                    if !ip.is_private() {
                        return Err(
                            "--host must be an RFC 1918 private address (e.g. 192.168.64.1)"
                                .to_owned(),
                        );
                    }
                    a.host = Some(ip);
                }
                other => return Err(format!("unknown option {other:?}")),
            }
        }
        if a.host.is_some() && !a.allow.is_empty() {
            return Err("--host takes no --allow-port (host mode refuses every Origin)".to_owned());
        }
        Ok(Some(a))
    }

    #[cfg(debug_assertions)]
    pub(super) fn main() -> ExitCode {
        let args = match parse(std::env::args().skip(1)) {
            Ok(Some(a)) => a,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}\n{USAGE}");
                return ExitCode::from(2);
            }
        };
        let keys = delu_native::DevKeys::with_service(
            args.service
                .clone()
                .unwrap_or_else(|| delu_native::DEV_SERVICE.to_owned()),
        );
        let mut routes: Vec<Route> = default_routes();
        for (name, url) in &args.upstream {
            let Some(r) = routes.iter_mut().find(|r| r.name == name) else {
                eprintln!("--upstream: no route called {name:?}");
                return ExitCode::from(2);
            };
            r.upstream.clone_from(url);
        }
        let bind_host = match args.host {
            Some(ip) => (delu_dev_proxy::bind_host(ip, args.port), ip.to_string()),
            None => (delu_dev_proxy::bind(args.port), "127.0.0.1".to_owned()),
        };
        let listener = match bind_host.0 {
            Ok(l) => l,
            Err(e) => {
                eprintln!("could not listen on {}:{}: {e}", bind_host.1, args.port);
                return ExitCode::from(1);
            }
        };
        match args.host {
            Some(ip) => println!(
                "delu-dev-proxy on http://{ip}:{} (host mode: peers in its /24 only, no Origin)",
                args.port
            ),
            None => println!(
                "delu-dev-proxy on http://127.0.0.1:{} (this machine only)",
                args.port
            ),
        }
        for r in &routes {
            let state = match keys.exists(r.name) {
                Ok(true) => "key found",
                Ok(false) => "no key (scripts/dev-keys.sh set)",
                Err(_) => "keychain unavailable",
            };
            println!("  /{:<18} -> {:<48} {state}", r.name, r.upstream);
        }
        let guard = match args.host {
            Some(ip) => Guard::with_host(args.port, ip),
            None => Guard::new(args.port, (!args.allow.is_empty()).then_some(args.allow)),
        };
        let mut proxy = Proxy::new(
            routes,
            Arc::new(delu_dev_proxy::KeychainKeys(keys)),
            guard,
            |line| eprintln!("{line}"),
        );
        if let Some(ip) = args.host {
            let o = ip.octets();
            proxy = proxy.with_peer_prefix([o[0], o[1], o[2]]);
        }
        if let Some(max) = args.max_calls {
            println!("  call cap: {max} forwarded requests");
            proxy = proxy.with_call_cap(max);
        }
        let proxy = Arc::new(proxy);
        match delu_dev_proxy::serve(&listener, &proxy) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(1)
            }
        }
    }

    #[cfg(not(debug_assertions))]
    pub(super) fn main() -> ExitCode {
        let _ = parse(std::env::args().skip(1));
        eprintln!(
            "delu-dev-proxy reads dev keys, which release builds never do. Run a debug build: dev-proxy"
        );
        ExitCode::from(2)
    }
}
