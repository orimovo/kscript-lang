use super::*;
use crate::catalogue::sets::tests::Home;
use std::cell::RefCell;

/// GitHub as this publisher fills it. `change` is what someone who controls
/// the network does to one file.
struct GitHub<'a> {
    home: &'a Home,
    tags: Vec<&'a str>,
    change: Option<(&'a str, Vec<u8>)>,
    asked: RefCell<Vec<String>>,
}

impl<'a> GitHub<'a> {
    fn new(home: &'a Home, tags: &[&'a str]) -> Self {
        Self {
            home,
            tags: tags.to_vec(),
            change: None,
            asked: RefCell::default(),
        }
    }

    fn fetch(&self, url: &str, most: usize) -> Option<Vec<u8>> {
        self.asked.borrow_mut().push(url.to_owned());
        if url == RELEASES {
            let list: Vec<_> = self
                .tags
                .iter()
                .map(|tag| json!({"tag_name":tag,"draft":false}))
                .collect();
            return Some(json!(list).to_string().into_bytes());
        }
        let (tag, file) = url.strip_prefix(DOWNLOADS)?.rsplit_once('/')?;
        if let Some((name, bytes)) = &self.change
            && *name == file
        {
            return Some(bytes.clone());
        }
        self.home
            .release(tag)
            .into_iter()
            .find(|(name, bytes)| name == file && bytes.len() <= most)
            .map(|(_, bytes)| bytes)
    }

    fn update(&self) -> Outcome {
        self.update_with(|_, _| true, &|_| false)
    }

    fn update_with(
        &self,
        runs: fn(&Installation, &Path) -> bool,
        running: &dyn Fn(&Path) -> bool,
    ) -> Outcome {
        let key = self.home.pin();
        let installation = Installation {
            root: &self.home.root,
            version: "1.0.0",
            key: &key,
            minimum: Some("catalog/5.1"),
            runs,
        };
        installation.update(&|url, most| self.fetch(url, most), running)
    }
}

fn moved(from: &str, to: &str) -> Outcome {
    Outcome::Moved {
        from: Some(from.into()),
        to: to.into(),
    }
}

/// The folders below `libraries`, without the lock.
fn kept(home: &Home) -> Vec<String> {
    let mut all = Vec::new();
    for release in fs::read_dir(home.root.join("libraries")).unwrap().flatten() {
        let name = release.file_name().to_string_lossy().into_owned();
        if name == LOCK {
            continue;
        }
        if release.path().is_dir() {
            for set in fs::read_dir(release.path()).unwrap().flatten() {
                all.push(format!("{name}/{}", set.file_name().to_string_lossy()));
            }
        }
    }
    all.sort();
    all
}

#[test]
fn the_newest_signed_release_becomes_a_set_of_its_own() {
    let home = Home::new();
    let github = GitHub::new(&home, &["catalog/11.1", "catalog/12.1", "catalog/9.1"]);
    assert_eq!(github.update(), moved("catalog/10.1", "catalog/12.1"));
    let set = home.set("1.0.0", "12.1");
    assert!(sets::intact(&set, (12, 1), &home.pin(), true));
    assert_eq!(kept(&home), ["1.0.0/12.1"]);
    assert!(!home.root.join("libraries").join(STAGE).exists());
    // bin is as the installer left it.
    assert_eq!(sets::tag(&home.bin(), &home.pin()), Some((10, 1)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(set.clone()), 0o700);
        assert_ne!(mode(set.join(sets::services())) & 0o100, 0);
    }
    // Then there is nothing to get, and nothing is downloaded.
    github.asked.borrow_mut().clear();
    assert_eq!(
        github.update(),
        Outcome::Current(Some("catalog/12.1".into()))
    );
    assert_eq!(*github.asked.borrow(), [RELEASES]);
}

#[test]
fn the_tag_never_goes_down_nor_below_the_rights_minimum() {
    let home = Home::new();
    let same = Outcome::Current(Some("catalog/10.1".into()));
    assert_eq!(GitHub::new(&home, &["catalog/9.1"]).update(), same);
    assert_eq!(GitHub::new(&home, &["catalog/10.1"]).update(), same);
    fs::remove_dir_all(home.bin()).unwrap();
    fs::create_dir(home.bin()).unwrap();
    let low = GitHub::new(&home, &["catalog/4.1"]).update();
    assert_eq!(low, Outcome::Current(None));
    assert!(kept(&home).is_empty());
}

#[test]
fn nothing_is_used_that_the_publisher_did_not_sign() {
    let home = Home::new();
    let older = |name: &str| {
        let files = home.release("catalog/11.1");
        files.into_iter().find(|(file, _)| file == name).unwrap().1
    };
    let asset = sets::services_asset();
    let cases = [
        (INDEX, b"{}".to_vec()),
        (SIGNATURE, vec![0; 64]),
        (FILE, b"other".to_vec()),
        (sets::EDITOR, b"other".to_vec()),
        (sets::RIGHTS, b"other".to_vec()),
        (&asset, b"other".to_vec()),
        // A file of an older signed release under the newest tag.
        (FILE, older(FILE)),
    ];
    for (file, bytes) in cases {
        let mut github = GitHub::new(&home, &["catalog/12.1"]);
        github.change = Some((file, bytes));
        let expected = Outcome::Unchecked {
            from: Some("catalog/10.1".into()),
            reason: Failure::Signature,
        };
        assert_eq!(github.update(), expected, "{file}");
        assert!(kept(&home).is_empty(), "{file}");
    }
}

#[test]
fn an_older_signed_index_under_a_newer_tag_is_a_replay() {
    let home = Home::new();
    let files = home.release("catalog/11.1");
    let index = files.into_iter().find(|(file, _)| file == INDEX).unwrap().1;
    let files = home.release("catalog/11.1");
    let signature = files.into_iter().find(|(file, _)| file == SIGNATURE);
    let signature = signature.unwrap().1;
    let fetch = |url: &str, _: usize| {
        if url == RELEASES {
            let list = json!([{"tag_name":"catalog/12.1","draft":false}]);
            return Some(list.to_string().into_bytes());
        }
        url.ends_with(INDEX)
            .then(|| index.clone())
            .or_else(|| url.ends_with(SIGNATURE).then(|| signature.clone()))
    };
    let key = home.pin();
    let installation = Installation {
        root: &home.root,
        version: "1.0.0",
        key: &key,
        minimum: None,
        runs: |_, _| true,
    };
    assert!(matches!(
        installation.update(&fetch, &|_| false),
        Outcome::Unchecked {
            reason: Failure::Signature,
            ..
        }
    ));
}

#[test]
fn a_set_this_compiler_cannot_run_is_not_installed() {
    let home = Home::new();
    let github = GitHub::new(&home, &["catalog/12.1"]);
    let outcome = github.update_with(|_, _| false, &|_| false);
    let expected = Outcome::NeedsNewer {
        from: Some("catalog/10.1".into()),
        to: "catalog/12.1".into(),
    };
    assert_eq!(outcome, expected);
    assert!(kept(&home).is_empty());
    assert!(!home.root.join("libraries").join(STAGE).exists());
}

#[test]
fn a_stopped_update_leaves_nothing_in_use_and_the_next_one_finishes() {
    let home = Home::new();
    // What a killed update or a full disk leaves: a part of the stage.
    let stage = home.put("libraries/.stage", "catalog/12.1");
    fs::remove_file(stage.join(sets::services())).unwrap();
    let choice = sets::choose(&home.bin(), "1.0.0", &home.pin());
    assert_eq!(choice.dir, home.bin());
    let mut github = GitHub::new(&home, &["catalog/12.1"]);
    github.change = Some((sets::EDITOR, Vec::new()));
    assert!(matches!(github.update(), Outcome::Unchecked { .. }));
    assert!(kept(&home).is_empty());
    github.change = None;
    assert_eq!(github.update(), moved("catalog/10.1", "catalog/12.1"));
}

#[test]
fn only_one_update_writes_at_a_time() {
    let home = Home::new();
    let libraries = home.root.join("libraries");
    let held = lock(&libraries).unwrap();
    let github = GitHub::new(&home, &["catalog/12.1"]);
    let expected = Outcome::Unchecked {
        from: Some("catalog/10.1".into()),
        reason: Failure::Busy,
    };
    assert_eq!(github.update(), expected);
    assert!(github.asked.borrow().is_empty());
    drop(held);
    assert_eq!(github.update(), moved("catalog/10.1", "catalog/12.1"));
}

#[test]
fn a_running_service_refuses_the_update_before_anything_changes() {
    let home = Home::new();
    let github = GitHub::new(&home, &["catalog/12.1"]);
    let outcome = github.update_with(|_, _| true, &|_| true);
    let expected = Outcome::Unchecked {
        from: Some("catalog/10.1".into()),
        reason: Failure::Running,
    };
    assert_eq!(outcome, expected);
    assert_eq!(*github.asked.borrow(), [RELEASES]);
    assert!(kept(&home).is_empty());
}

#[test]
fn a_damaged_set_is_fetched_again() {
    let home = Home::new();
    let github = GitHub::new(&home, &["catalog/12.1"]);
    github.update();
    let set = home.set("1.0.0", "12.1");
    for file in [FILE.to_owned(), sets::services()] {
        fs::write(set.join(&file), "changed").unwrap();
        assert!(matches!(github.update(), Outcome::Moved { .. }), "{file}");
        assert!(sets::intact(&set, (12, 1), &home.pin(), true), "{file}");
    }
}

#[test]
fn the_new_set_and_the_one_before_stay_and_a_running_one_too() {
    let home = Home::new();
    for tag in ["11.1", "12.1"] {
        home.put(&format!("libraries/1.0.0/{tag}"), &format!("catalog/{tag}"));
    }
    home.put("libraries/0.9.0/8.1", "catalog/8.1");
    let used = home.put("libraries/0.8.0/7.1", "catalog/7.1");
    let github = GitHub::new(&home, &["catalog/13.1"]);
    github.update_with(|_, _| true, &|program| program.starts_with(&used));
    assert_eq!(kept(&home), ["0.8.0/7.1", "1.0.0/12.1", "1.0.0/13.1"]);
    // A file that is not of a set keeps its folder, and that is no failure.
    let other = home.set("1.0.0", "12.1").join("mine");
    fs::write(&other, "").unwrap();
    let github = GitHub::new(&home, &["catalog/14.1"]);
    assert_eq!(github.update(), moved("catalog/13.1", "catalog/14.1"));
    assert!(other.exists());
}

#[test]
fn asking_writes_nothing() {
    let home = Home::new();
    let github = GitHub::new(&home, &["catalog/12.1"]);
    let key = home.pin();
    let installation = Installation {
        root: &home.root,
        version: "1.0.0",
        key: &key,
        minimum: None,
        runs: |_, _| true,
    };
    let fetch = |url: &str, most: usize| github.fetch(url, most);
    let expected = Outcome::Available {
        from: Some("catalog/10.1".into()),
        to: "catalog/12.1".into(),
    };
    assert_eq!(installation.check(&fetch), expected);
    assert!(!home.root.join("libraries").exists());
    let offline = installation.check(&|_, _| None);
    assert!(matches!(
        offline,
        Outcome::Unchecked {
            reason: Failure::Download,
            ..
        }
    ));
}

/// The released catalogue passes the checks of this compiler, and a changed
/// host adapter does not. Skips without the released catalogue.
#[test]
fn the_released_catalogue_runs_on_this_compiler() {
    let Some(released) = std::env::var_os("KSCRIPT_CATALOG").map(PathBuf::from) else {
        eprintln!("skipped: needs the released library catalogue");
        return;
    };
    let editor = released.with_file_name(sets::EDITOR);
    let (catalogue, editor) = (fs::read(released).unwrap(), fs::read(editor).unwrap());
    let home = Home::new();
    let key = home.pin();
    let installation = Installation {
        root: &home.root,
        version: "1.0.0",
        key: &key,
        minimum: None,
        runs: |_, _| true,
    };
    let runs = |catalogue: &[u8]| {
        let stage = home.put("stage", "catalog/12.1");
        fs::remove_file(stage.join(sets::RIGHTS)).unwrap();
        fs::write(stage.join(FILE), catalogue).unwrap();
        fs::write(stage.join(sets::EDITOR), &editor).unwrap();
        home.sign(&stage, "catalog/12.1");
        installation.runs(&stage)
    };
    assert!(runs(&catalogue));
    let mut changed: Value = serde_json::from_slice(&catalogue).unwrap();
    changed["files"]["kscript-http/src/index.kscript"] = json!("export fn x(): int => 1\n");
    assert!(!runs(changed.to_string().as_bytes()));
}

#[test]
fn libraries_go_with_the_installed_release_and_hand_over_once() {
    let asked = RefCell::new(Vec::new());
    let after = |request, current, reply: Value| {
        chosen(
            request,
            current,
            &reply,
            || {
                asked.borrow_mut().push("new command");
                json!({"state":"moved"})
            },
            || {
                asked.borrow_mut().push("here");
                Some(json!({"state":"current"}))
            },
        )
    };
    let here = json!({"version":"1.0.0","installed":"1.0.0"});
    after(Request::Newer, "1.0.0", here.clone());
    after(Request::Stable, "1.0.0", here.clone());
    after(Request::Candidate, "1.0.0", here.clone());
    assert_eq!(asked.take(), ["here", "here", "here"]);
    // An exact release is asked for, and nothing else.
    assert_eq!(after(Request::Exact("1.0.0"), "1.0.0", here), None);
    // The release that was just installed does its own libraries.
    let newer = json!({"version":"2.0.0","installed":"2.0.0"});
    after(Request::Newer, "1.0.0", newer);
    assert_eq!(asked.take(), ["new command"]);
    // Another release in use keeps what it came with.
    let kept = json!({"version":"0.9.0","installed":"1.0.0"});
    let skipped = after(Request::Stable, "1.0.0", kept).unwrap();
    assert_eq!(skipped, json!({"state":"skipped","using":"0.9.0"}));
    assert!(asked.take().is_empty());
}

#[test]
fn a_person_reads_what_became_of_the_libraries() {
    let said = |libraries: Value| lines(&libraries).join("\n");
    assert_eq!(
        said(json!({"state":"current","tag":"catalog/2.1"})),
        "Libraries are current (catalog/2.1)."
    );
    let moved = said(json!({"state":"moved","from":"catalog/1.1","tag":"catalog/2.1"}));
    assert!(moved.starts_with("Libraries moved from catalog/1.1 to catalog/2.1."));
    assert!(moved.contains("kscript lib update before the library rights work again"));
    assert_eq!(
        said(json!({"state":"needsNewerKScript","tag":"catalog/1.1","available":"catalog/2.1"})),
        "Newer libraries (catalog/2.1) need a newer KScript. Yours stay: catalog/1.1."
    );
    let failed = json!({"state":"unchecked","tag":"catalog/1.1","reason":"the download failed"});
    assert!(said(failed.clone()).contains("Yours stay: catalog/1.1."));
    assert_eq!(status(&failed), ExitCode::from(1));
    assert_eq!(status(&json!({"state":"current"})), ExitCode::SUCCESS);
    assert!(said(Value::Null).is_empty());
}
