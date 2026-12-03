//! Integration tests: the public API through the `testing` doubles.

use delu_ports::{
    Clock, FixedClock, HttpMethod, HttpRequest, IdGen, MemoryVault, PortError, SecretValue,
    SeqIdGen, Vault, VaultPath, ulid,
};
use futures::executor::block_on;

#[test]
fn vault_round_trip_through_trait_object_free_generics() {
    fn save<V: Vault>(v: &V, path: &str, text: &str) -> Result<(), PortError> {
        let p = VaultPath::new(path)?;
        block_on(v.write(&p, text.as_bytes()))
    }
    let v = MemoryVault::new();
    save(&v, "n/one.md", "# One").unwrap();
    assert!(matches!(save(&v, "../x", ""), Err(PortError::Path(_))));
    assert_eq!(v.get_string("n/one.md").as_deref(), Some("# One"));
}

#[test]
fn append_only_log_grows() {
    let v = MemoryVault::new();
    let p = VaultPath::new(".delu/annotations/a.jsonl").unwrap();
    for line in ["{}\n", "{}\n", "{}\n"] {
        block_on(v.append(&p, line.as_bytes())).unwrap();
    }
    assert_eq!(block_on(v.stat(&p)).unwrap().len, 9);
}

#[test]
fn doubles_are_deterministic() {
    let c = FixedClock::new(42);
    assert_eq!((c.now_ms(), c.now_ms()), (42, 42));
    let g = SeqIdGen::new("x");
    let ids: Vec<_> = (0..3).map(|_| g.new_id()).collect();
    assert_eq!(ids, ["x0001", "x0002", "x0003"]);
}

#[test]
fn secrets_and_requests_do_not_leak_in_debug() {
    let s = SecretValue::new("hunter2");
    assert!(!format!("{s:?}").contains("hunter2"));
    let r = HttpRequest::new(HttpMethod::Post, "https://x.test").header("x-api-key", "hunter2");
    assert!(!format!("{r:?}").contains("hunter2"));
}

#[test]
fn ulid_is_26_crockford_chars() {
    let u = ulid(1_700_000_000_000, 0x00AB_CDEF);
    assert_eq!(u.len(), 26);
    assert!(
        u.chars()
            .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
    );
}
