//! Against the files that the publisher's release job wrote (kscript-libraries
//! #544), cut to two libraries, with a made-up second version of one.
use super::*;

const RIGHTS_LIST: &str = r#"{"packages":{"kscript/auth":{"0.1.0-rc.29":{"digest":"k1:88f59d7dfaa0d9fa864c32f8c62048a0ed030c94c545f384add9356986f4e654","reason":"Example reason","rights":[]},"0.1.1":{"digest":"k1:f7f206faf72d528dbee2b49baff4f7491828222848ed3261e91a4799a1f4a922","rights":["service"]}},"kscript/crypto":{"0.1.0-rc.11":{"digest":"k1:e719347a4ca184ad428b098811aa40ee9475df653a9ecabd8fb92b8e603d7c1b","rights":["service"]}}},"schemaVersion":1}"#;
const WITHDRAWN: &str = r#"{"schemaVersion":1,"withdrawn":[{"digest":"k1:88f59d7dfaa0d9fa864c32f8c62048a0ed030c94c545f384add9356986f4e654","name":"kscript/auth","reason":"Example reason","version":"0.1.0-rc.29"}]}"#;

const BAD: Loaded = Loaded {
    name: "kscript/auth",
    version: "0.1.0-rc.29",
    digest: "k1:88f59d7dfaa0d9fa864c32f8c62048a0ed030c94c545f384add9356986f4e654",
};
const GOOD: Loaded = Loaded {
    name: "kscript/auth",
    version: "0.1.1",
    digest: "k1:f7f206faf72d528dbee2b49baff4f7491828222848ed3261e91a4799a1f4a922",
};

fn both() -> Lists {
    Lists::read(Some(RIGHTS_LIST.as_bytes()), Some(WITHDRAWN.as_bytes())).unwrap()
}

#[test]
fn rights_belong_to_the_bytes_of_a_version() {
    let lists = both();
    assert_eq!(lists.rights(GOOD), ["service"]);
    assert!(lists.refusal(GOOD).is_none());
    for other in [
        Loaded {
            version: "0.1.2",
            ..GOOD
        },
        Loaded {
            digest: BAD.digest,
            ..GOOD
        },
        Loaded {
            name: "kscript/crypto",
            ..GOOD
        },
    ] {
        assert!(lists.rights(other).is_empty());
    }
}

#[test]
fn a_withdrawn_or_stripped_version_is_refused_with_its_reason() {
    let either = [
        both(),
        Lists::read(Some(RIGHTS_LIST.as_bytes()), None).unwrap(),
        Lists::read(None, Some(WITHDRAWN.as_bytes())).unwrap(),
    ];
    for lists in either {
        let refused = lists.refusal(BAD).unwrap();
        assert_eq!(refused["code"], "KS_LIBRARY_WITHDRAWN");
        assert_eq!(refused["reason"], "Example reason");
        assert_eq!(refused["version"], "0.1.0-rc.29");
        assert_eq!(
            refused["help"],
            "Run: kscript lib update kscript/auth. Programs already built or deployed keep running this version until they are built again."
        );
        assert!(lists.rights(BAD).is_empty());
        // Other bytes under that version are not what was withdrawn.
        assert!(
            lists
                .refusal(Loaded {
                    digest: GOOD.digest,
                    ..BAD
                })
                .is_none()
        );
    }
}

#[test]
fn a_list_that_cannot_be_read_is_no_empty_list() {
    for bad in [
        "",
        "{}",
        r#"{"schemaVersion":2,"packages":{}}"#,
        r#"{"schemaVersion":1,"packages":{"kscript/auth":{"1.0.0":{"digest":"k1:x","rights":[1]}}}}"#,
        r#"{"schemaVersion":1,"packages":{"kscript/auth":{"1.0.0":{"rights":[]}}}}"#,
    ] {
        assert!(Lists::read(Some(bad.as_bytes()), None).is_err(), "{bad}");
    }
    for bad in [
        r#"{"schemaVersion":1}"#,
        r#"{"schemaVersion":1,"withdrawn":[{"name":"a"}]}"#,
    ] {
        assert!(Lists::read(None, Some(bad.as_bytes())).is_err(), "{bad}");
    }
    let none = Lists::read(None, None).unwrap();
    assert!(none.rights(GOOD).is_empty() && none.refusal(BAD).is_none());
}

#[test]
fn a_reason_that_cannot_be_shown_still_withdraws_and_touches_no_other_library() {
    let long = "a".repeat(501);
    for reason in [json!("a\nb"), json!(long), json!(""), json!(7), Value::Null] {
        let mut withdrawn: Value = serde_json::from_str(WITHDRAWN).unwrap();
        withdrawn["withdrawn"][0]["reason"] = reason.clone();
        let mut rights: Value = serde_json::from_str(RIGHTS_LIST).unwrap();
        rights["packages"][BAD.name][BAD.version]["reason"] = reason.clone();
        let (withdrawn, rights) = (withdrawn.to_string(), rights.to_string());
        for lists in [
            Lists::read(None, Some(withdrawn.as_bytes())).unwrap(),
            Lists::read(Some(rights.as_bytes()), None).unwrap(),
        ] {
            let refused = lists.refusal(BAD).unwrap();
            assert_eq!(
                refused["reason"], "its reason cannot be shown here",
                "{reason}"
            );
            assert!(lists.refusal(GOOD).is_none());
        }
    }
}

#[test]
fn an_unknown_right_is_not_given_and_the_others_are() {
    let rights = RIGHTS_LIST.replace(r#"["service"]"#, r#"["camera","service"]"#);
    let lists = Lists::read(Some(rights.as_bytes()), None).unwrap();
    assert_eq!(lists.rights(GOOD), ["service"]);
}

#[test]
fn other_bytes_under_a_withdrawn_version_get_a_warning() {
    let other = Loaded {
        digest: GOOD.digest,
        ..BAD
    };
    for lists in [
        Lists::read(Some(RIGHTS_LIST.as_bytes()), None).unwrap(),
        Lists::read(None, Some(WITHDRAWN.as_bytes())).unwrap(),
    ] {
        assert_eq!(
            lists.warning(other).unwrap(),
            "kscript: this copy of kscript/auth 0.1.0-rc.29 has other bytes than the one that the publisher withdrew, so it is loaded. The reason given for that one: Example reason"
        );
        // What is refused has no warning, and neither has another version.
        assert!(lists.warning(BAD).is_none() && lists.warning(GOOD).is_none());
    }
}

#[test]
fn the_newest_version_is_the_highest_and_not_the_last_as_text() {
    let data: Value = serde_json::from_str(
        r#"{"packages":{"kscript/probe":{"0.10.0":{},"0.9.0":{},"0.10.0-rc.2":{}}}}"#,
    )
    .unwrap();
    assert_eq!(newest_in(&data, "kscript/probe").unwrap(), "0.10.0");
    assert!(newest_in(&data, "kscript/other").is_none());
}

#[test]
fn a_damaged_packages_list_does_not_stop_a_release_that_is_read() {
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    let folder = std::env::temp_dir().join(format!("ks-listed-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let signer = SigningKey::from_bytes(&[7; 32]);
    let key: String = (signer.verifying_key().as_bytes().iter())
        .map(|b| format!("{b:02x}"))
        .collect();
    let index = json!({"schemaVersion": 1, "registry": "orimovo/kscript-libraries",
    "channel": "prerelease", "tag": "catalog/9.1", "sha256": {
        "kscript-withdrawn-v1.json": format!("{:x}", Sha256::digest(WITHDRAWN)),
        "kscript-packages-v1.json": format!("{:x}", Sha256::digest("as it was")),
    }})
    .to_string();
    let file = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
    file("kscript-registry-v1.json", index.as_bytes());
    file(
        "kscript-registry-v1.sig",
        &signer.sign(index.as_bytes()).to_bytes(),
    );
    file("kscript-withdrawn-v1.json", WITHDRAWN.as_bytes());
    file("kscript-packages-v1.json", b"changed");
    let newest = crate::newest::Newest::accepted(None, Some(&folder), Some(&key), None);
    let published = published_by(newest.unwrap().unwrap()).unwrap();
    assert!(published.lists.refusal(BAD).is_some());
    assert!(published.packages.is_null());
    std::fs::remove_dir_all(&folder).unwrap();
}
