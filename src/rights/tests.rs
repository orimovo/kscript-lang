use super::*;
use crate::json::json;
use ed25519_dalek::{Signer, SigningKey};

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A key that is made for this run and kept nowhere.
fn key() -> SigningKey {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let seed = format!("{}{:?}", std::process::id(), now);
    SigningKey::from_bytes(&Sha256::digest(seed).into())
}

fn hex(key: &SigningKey) -> String {
    let bytes = key.verifying_key().to_bytes();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Release {
    index: Vec<u8>,
    signature: Vec<u8>,
    list: Vec<u8>,
    catalogue: Vec<u8>,
}

fn client() -> Value {
    json!({"version":"1.0.0","rights":["edit","listen","service","write"],"files":{
        "kscript.json":sha(b"manifest"),"src/index.kscript":sha(b"entry"),
        "src/types.kscript":sha(b"part")}})
}

fn release(key: &SigningKey, list: Value) -> Release {
    signed(key, list, "catalog/7.1")
}

/// The list in a release whose index has this tag.
fn signed(key: &SigningKey, list: Value, tag: &str) -> Release {
    let (list, catalogue) = (list.to_string().into_bytes(), b"{}".to_vec());
    let index = json!({"schemaVersion":1,"registry":"orimovo/kscript-libraries",
        "channel":"stable","tag":tag,"sha256":{
            "kscript-libraries-v1.json":sha(&catalogue),
            "kscript-rights-v1.json":sha(&list)}});
    let index = index.to_string().into_bytes();
    Release {
        signature: key.sign(&index).to_bytes().to_vec(),
        index,
        list,
        catalogue,
    }
}

fn list(entry: Value) -> Value {
    json!({"schemaVersion":1,"tag":"catalog/7.1","packages":{"kscript/client":entry}})
}

impl Release {
    fn check(&self, key: &str, minimum: Option<&str>) -> Option<List> {
        let catalogue = Some(self.catalogue.as_slice());
        check(
            &self.index,
            &self.signature,
            &self.list,
            catalogue,
            key,
            minimum,
        )
    }
}

fn loaded() -> Loaded<'static> {
    // Leaked, so that each case can change one field.
    let digest = |bytes: &[u8]| &*Box::leak(sha(bytes).into_boxed_str());
    Loaded {
        name: "kscript/client",
        version: "1.0.0",
        manifest: digest(b"manifest"),
        entry: digest(b"entry"),
        parts: BTreeMap::from([("types.kscript".to_owned(), sha(b"part"))]),
    }
}

/// A right above the ceiling of the name is dropped, not given.
#[test]
fn the_signed_list_gives_what_the_ceiling_allows() {
    let key = key();
    let made = release(&key, list(client()));
    let held = made.check(&hex(&key), Some("catalog/7.1")).unwrap();
    assert_eq!(given(&held, &loaded()), ["edit", "service", "write"]);
    // Without the catalogue, as in a production installation.
    let alone = check(
        &made.index,
        &made.signature,
        &made.list,
        None,
        &hex(&key),
        None,
    );
    assert_eq!(
        given(&alone.unwrap(), &loaded()),
        ["edit", "service", "write"]
    );
}

#[test]
fn a_list_that_is_not_the_publishers_is_none() {
    let (publisher, other) = (key(), SigningKey::from_bytes(&[7; 32]));
    let good = release(&publisher, list(client()));
    let ours = hex(&publisher);
    assert!(good.check(&ours, None).is_some());
    assert!(good.check(&hex(&other), None).is_none());
    assert!(good.check(&ours, Some("catalog/7.2")).is_none());
    assert!(good.check(&ours, Some("catalog/8.1")).is_none());

    let mut changed = release(&publisher, list(client()));
    changed.signature[0] ^= 1;
    assert!(changed.check(&ours, None).is_none());
    changed.signature.clear();
    assert!(changed.check(&ours, None).is_none());

    let mut changed = release(&publisher, list(client()));
    changed.list.push(b'\n');
    assert!(changed.check(&ours, None).is_none(), "another digest");
    let mut changed = release(&publisher, list(client()));
    changed.catalogue.push(b'\n');
    assert!(changed.check(&ours, None).is_none(), "two releases mixed");
}

#[test]
fn a_list_that_is_not_read_in_full_is_none() {
    let key = key();
    let ours = hex(&key);
    let with = |change: fn(&mut Value)| {
        let mut made = list(client());
        change(&mut made);
        release(&key, made).check(&ours, None)
    };
    assert!(with(|_| {}).is_some());
    assert!(with(|list| list["tag"] = json!("catalog/7.2")).is_none());
    assert!(with(|list| list["schemaVersion"] = json!(2)).is_none());
    assert!(with(|list| list["packages"] = json!([])).is_none());
    assert!(with(|list| list["packages"]["kscript/client"]["rights"] = json!(["root"])).is_none());
    assert!(with(|list| list["packages"]["kscript/client"]["files"] = json!(1)).is_none());
    assert!(with(|list| list["packages"]["kscr1pt/client"] = client()).is_none());
}

#[test]
fn only_the_bytes_that_the_list_names_get_rights() {
    let key = key();
    let held = release(&key, list(client()))
        .check(&hex(&key), None)
        .unwrap();
    let case = |change: fn(&mut Loaded)| {
        let mut other = loaded();
        change(&mut other);
        given(&held, &other).len()
    };
    assert_eq!(case(|_| {}), 3);
    assert_eq!(case(|p| p.name = "kscript/bucket"), 0);
    assert_eq!(case(|p| p.name = "kscr1pt/client"), 0);
    assert_eq!(case(|p| p.version = "1.0.1"), 0);
    assert_eq!(case(|p| p.manifest = "0"), 0);
    assert_eq!(case(|p| p.entry = "0"), 0);
    assert_eq!(case(|p| p.parts.clear()), 0);
    assert_eq!(
        case(|p| drop(p.parts.insert("types.kscript".into(), "0".into()))),
        0
    );
    assert_eq!(
        case(|p| drop(p.parts.insert("more.kscript".into(), "0".into()))),
        0
    );
}

#[test]
fn a_list_older_than_the_compiled_minimum_is_none() {
    let key = key();
    let taken = |tag: &str| {
        let mut made = list(client());
        made["tag"] = json!(tag);
        signed(&key, made, tag).check(&hex(&key), MINIMUM).is_some()
    };
    assert!(!taken("catalog/1354.1"));
    assert!(!taken("catalog/1356.0"));
    assert!(taken("catalog/1356.1"));
    assert!(taken("catalog/1357.1"));
}

/// The ceiling is the table that the libraries repository keeps in step with
/// its code.
#[test]
fn the_ceiling_is_the_table() {
    let with = |right: &str| {
        let names = CEILING.iter().filter(|(_, rights)| rights.contains(&right));
        names.map(|(name, _)| *name).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(with("listen"), "rooms routes session");
    assert_eq!(with("write"), "bucket client");
    assert_eq!(with("edit"), "bucket client");
    assert_eq!(
        with("handlers"),
        "bucket client console database job queue schedule"
    );
    assert_eq!(
        with("service"),
        "ai auth bucket client crypto database event job mail oidc oidc-provider orm queue \
         redis report rooms schedule search-server session shared sql worker"
    );
}
