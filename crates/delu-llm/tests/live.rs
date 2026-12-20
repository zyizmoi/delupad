//! Live tests: a tiny real call per provider whose dev key exists. Providers without a key are
//! skipped, so the test passes on a machine with no keys at all.
//!
//! ```text
//! scripts/dev-keys.sh set anthropic        # once per key
//! cargo test -p delu-llm --features live -- --nocapture
//! ```
//!
//! The keys come from the OS keychain (`DevKeys`, debug builds only); nothing is read from the
//! environment or a file. Each call asks for at most 16 output tokens. The whole run has a spend cap
//! ([`CAP`]); a provider is skipped once the cap is reached. Nothing here prints a key.
#![cfg(all(feature = "live", not(target_family = "wasm")))]
#![allow(clippy::pedantic, clippy::disallowed_methods, missing_docs)]

use std::sync::Arc;

use delu_ai::{CompletionRequest, Message, MicroUsd, PriceTable, ProviderConfig, Role, SessionKey};
use delu_llm::{DEV_PROVIDER_IDS, client_for, config_for_id, credential_id};
use delu_native::DevKeys;
use delu_ports::{MemorySecretStore, SecretStore, SecretValue};
use futures::executor::block_on;

/// The most the whole run may spend: five cents.
const CAP: MicroUsd = MicroUsd(50_000);
/// Charged for a call whose model has no known price (and no reported cost): one cent.
const UNKNOWN_PRICE: MicroUsd = MicroUsd(10_000);

/// A cheap model for each provider id.
fn model_for(id: &str) -> &'static str {
    match id {
        "anthropic" => "claude-haiku-5-5",
        "openai" => "gpt-6.1-terra",
        "openrouter" | "vercel-ai-gateway" => "anthropic/claude-haiku-5.5",
        "google" => "gemini-3.8-flash",
        "opencode-go" => "kimi-k3",
        "deepseek" => "deepseek-chat",
        other => panic!("no live model for {other}"),
    }
}

fn request(config: &ProviderConfig) -> CompletionRequest {
    let mut req = CompletionRequest::new(
        config.model_ref(),
        "You answer with one word.",
        vec![Message::text(Role::User, "Reply with the single word: ok")],
    );
    req.max_output_tokens = Some(16);
    if config.provider.capabilities().requires_session_key {
        req.session_key = Some(SessionKey::derive(&["delu-live-test"]));
    }
    req
}

#[test]
fn a_tiny_real_call_per_provider_with_a_dev_key() {
    let keys = DevKeys::new();
    let prices = PriceTable::bundled();
    let mut spent = MicroUsd(0);
    let (mut ran, mut skipped) = (Vec::new(), Vec::new());

    for id in DEV_PROVIDER_IDS {
        let key = match keys.get(id) {
            Ok(Some(k)) => k,
            Ok(None) => {
                skipped.push(format!("{id} (no key)"));
                continue;
            }
            Err(e) => {
                skipped.push(format!("{id} ({e})"));
                continue;
            }
        };
        if spent >= CAP {
            skipped.push(format!("{id} (spend cap reached)"));
            continue;
        }
        let config = config_for_id(id, model_for(id)).expect("a known id");
        let secrets = Arc::new(MemorySecretStore::new());
        block_on(secrets.set(
            &format!("provider/{}", credential_id(&config.provider)),
            SecretValue::new(key.expose()),
        ))
        .expect("the in-memory store accepts a key");
        let client =
            client_for(&config, secrets, "delu-llm-live-test").expect("settings are valid");
        let reply = block_on(client.complete(request(&config)))
            .unwrap_or_else(|e| panic!("{id}: the live call failed: {e}"));
        assert!(!reply.text.trim().is_empty(), "{id}: an empty reply");
        let cost = prices
            .cost(&config.model, &reply.usage)
            .unwrap_or(UNKNOWN_PRICE);
        spent = MicroUsd(spent.0 + cost.0);
        println!(
            "live {id}: ok, {} in / {} out tokens, about {cost}",
            reply.usage.total_input(),
            reply.usage.output
        );
        ran.push(id);
    }
    println!("live: ran {ran:?}; skipped {skipped:?}; spent about {spent} of {CAP}");
}
